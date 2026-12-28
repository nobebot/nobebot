import { slideIn } from "../blur";

/** How far a list stays away from the edge of the window. */
const EDGE = 8;
const GAP = 4;

/** Where the box belongs, in pixels of the window. */
export type Place = Pick<DOMRect, "left" | "top" | "bottom">;

/**
 * Shows the box, which has to be a manual popover, below the place, or above it if there is more room.
 * If it would be lower than `least` there, it covers the place. Says whether it is below.
 */
export function put(box: HTMLElement, { left, top, bottom }: Place, gap = GAP, least = 0): boolean {
  box.style.maxHeight = "";
  // Above everything, also above a dialog.
  if (!box.matches(":popover-open")) box.showPopover();
  const below = innerHeight - bottom - gap - EDGE;
  const above = top - gap - EDGE;
  const { offsetWidth: width, offsetHeight: height } = box;
  const isBelow = height <= below || below >= above;
  const isTight = Math.max(below, above) < Math.min(height, least);
  const room = Math.min(height, isTight ? innerHeight - 2 * EDGE : isBelow ? below : above);
  if (room < height) box.style.maxHeight = `${room}px`;
  box.style.left = `${Math.max(EDGE, Math.min(left, innerWidth - width - EDGE))}px`;
  const wanted = isBelow ? bottom + gap : top - gap - room;
  box.style.top = `${Math.max(EDGE, Math.min(wanted, innerHeight - room - EDGE))}px`;
  return isBelow;
}

/** The same to the right of the place, in the middle of its height. */
export function putBeside(box: HTMLElement, { right, top, height }: DOMRect, gap = GAP): void {
  box.style.maxHeight = "";
  if (!box.matches(":popover-open")) box.showPopover();
  const wanted = top + (height - box.offsetHeight) / 2;
  box.style.left = `${right + gap}px`;
  box.style.top = `${Math.max(EDGE, Math.min(wanted, innerHeight - box.offsetHeight - EDGE))}px`;
}

/** A list or a menu that goes away as soon as the user turns to something else. */
export class Popup {
  #box: HTMLElement;
  #close: () => void;
  #listeners: AbortController | undefined;

  constructor(box: HTMLElement, onClose: () => void = () => {}) {
    this.#box = box;
    this.#close = onClose;
  }

  get isOpen(): boolean {
    return this.#listeners !== undefined;
  }

  /** A click on the owner does not close it, because that is up to the owner. */
  open(place: Place, owner?: Element, least = 0): void {
    // It may only have a new place or other entries.
    const isNew = !this.isOpen;
    this.close();
    const isBelow = put(this.#box, place, GAP, least);
    if (isNew) slideIn(this.#box, isBelow ? "up" : "down");
    this.#listeners = new AbortController();
    const { signal } = this.#listeners;
    const isPart = (target: EventTarget | null) =>
      target instanceof Node && (this.#box.contains(target) || owner?.contains(target));
    const closeOutside = ({ target }: Event) => {
      if (!isPart(target)) this.close();
    };
    window.addEventListener("pointerdown", closeOutside, { capture: true, signal });
    // What it belongs to moves away. It may also have moved just before, and the
    // event comes only now.
    const { left, top } = place;
    const hasMoved = () => {
      const now = owner?.getBoundingClientRect();
      return now?.left !== left || now.top !== top;
    };
    window.addEventListener("scroll", (event) => hasMoved() && closeOutside(event), { capture: true, signal });
    window.addEventListener("resize", () => this.close(), { signal });
    window.addEventListener("blur", () => this.close(), { signal });
  }

  close(): void {
    if (!this.#listeners) return;
    this.#listeners.abort();
    this.#listeners = undefined;
    if (this.#box.isConnected) this.#box.hidePopover();
    this.#close();
  }
}

/** Moves in a list with the arrow keys. Says where to, if it was such a key. */
export function step(key: string, index: number, count: number): number | undefined {
  const to = {
    ArrowDown: index + 1,
    ArrowUp: index < 0 ? count - 1 : index - 1,
    PageDown: index + 10,
    PageUp: index - 10,
    Home: 0,
    End: count - 1,
  }[key];
  return to === undefined ? undefined : Math.max(0, Math.min(to, count - 1));
}
