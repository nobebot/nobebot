import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";

/** Where the bar belongs. Matches `Place` in src-tauri/src/dock.rs. */
export interface Place {
  /** The middle of the bar, in pixels of the window. */
  x: number;
  y: number;
  /** Only the desktop itself can move windows, as on Wayland. */
  is_fixed: boolean;
}

/** How far the mouse has to move before a click becomes a drag. */
const DRAG_DISTANCE = 4;

let sent = "";

/** Everything else in the window lets clicks through to what is below. */
export function setParts(rects: DOMRect[]): void {
  const parts = rects.map(({ x, y, width, height }) => ({ x, y, width, height }));
  const now = JSON.stringify(parts);
  if (now === sent) return;
  sent = now;
  void invoke("set_dock_parts", { parts });
}

/** The page was hidden, or belongs to another window now. */
export function forgetParts(): void {
  sent = "";
}

interface Drag {
  place: () => Place;
  /** The bar has a new place. */
  move: (place: Place) => void;
  /** The mouse has gone this far on the screen. */
  step: (x: number, y: number) => void;
  begin: () => void;
  end: () => void;
}

/** Lets the user drag the element. Says whether that is why a click has come. */
export function setUpDrag(element: HTMLElement, { place, move, step: tell, begin, end }: Drag): () => boolean {
  let pressed: { x: number; y: number } | undefined;
  let isDragging = false;
  let wasDragged = false;
  /** One step at a time, and never more than one that waits. */
  let step: Promise<void> | undefined;
  let isBehind = false;
  let last: [number, number] = [0, 0];

  const follow = async (grip: [number, number] | null) => {
    const now = await invoke<Place | null>("drag_dock", { grip });
    if (now) move(now);
    if (!isBehind) return;
    isBehind = false;
    await follow(null);
  };

  element.addEventListener("mousedown", (event) => {
    if (event.button !== 0) return;
    pressed = { x: event.clientX, y: event.clientY };
    wasDragged = false;
  });
  document.addEventListener("mousemove", (event) => {
    if (!(event.buttons & 1)) return finish();
    if (isDragging) {
      tell(event.screenX - last[0], event.screenY - last[1]);
      last = [event.screenX, event.screenY];
      if (step) isBehind = true;
      else step = follow(null).finally(() => (step = undefined));
      return;
    }
    if (!pressed || Math.hypot(event.clientX - pressed.x, event.clientY - pressed.y) < DRAG_DISTANCE) return;
    const { x, y, is_fixed } = place();
    const grip: [number, number] = [x - event.clientX, y - event.clientY];
    pressed = undefined;
    wasDragged = true;
    if (is_fixed) return void getCurrentWindow().startDragging();
    isDragging = true;
    last = [event.screenX, event.screenY];
    begin();
    step = follow(grip).finally(() => (step = undefined));
  });
  const finish = () => {
    pressed = undefined;
    if (!isDragging) return;
    isDragging = false;
    // The click comes right after this, if there is one.
    window.setTimeout(() => (wasDragged = false));
    void Promise.resolve(step).then(async () => {
      await invoke("drop_dock");
      end();
    });
  };
  document.addEventListener("mouseup", finish);
  return () => {
    const was = wasDragged;
    wasDragged = false;
    return was;
  };
}
