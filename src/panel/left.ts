import { softenEdge } from "../blur";
import { find } from "./dom";
import { recall, remember } from "./own";
import { text } from "./text";

const left = find("left", HTMLElement);

/** A narrow strip that opens when it is needed, or stays open. */
export function setUpLeft(): void {
  left.setAttribute("aria-label", text.left);
  softenEdge(left);
  showPinned();
}

export function isPinned(): boolean {
  return recall("left-pinned") === "true";
}

/** Whether the strip stays open, also after a restart. */
export function pin(isOn: boolean): void {
  remember("left-pinned", String(isOn));
  showPinned();
}

/**
 * Keeps the strip closed until the mouse comes to it from elsewhere. For when it
 * only appears below the mouse, which would push the conversation aside.
 */
export function keepLeftNarrow(): void {
  left.classList.add("still");
  const follow = ({ target }: PointerEvent) => {
    if (target instanceof Node && left.contains(target)) return;
    left.classList.remove("still");
    document.removeEventListener("pointermove", follow);
  };
  document.addEventListener("pointermove", follow);
}

function showPinned(): void {
  document.body.classList.toggle("pinned", isPinned());
}
