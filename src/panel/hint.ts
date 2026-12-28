import { el } from "./dom";
import { put, putBeside } from "./popup";

const DELAY = 450;

const box = el("div", "hint");
box.setAttribute("aria-hidden", "true");
box.popover = "manual";
let owner: Element | undefined;
let timer: number | undefined;

/**
 * Explains something when the mouse stays on it, or when the keyboard gets to it. On the
 * right, it does not cover what is below.
 */
export function hint(element: HTMLElement, content: string, side: "below" | "right" = "below"): void {
  element.toggleAttribute("data-hint-right", side === "right");
  if ((element.dataset.hint ?? "") === content) return;
  if (content) element.dataset.hint = content;
  else delete element.dataset.hint;
  // Screen readers do not need to say the same twice.
  const isKnown = [element.getAttribute("aria-label"), element.textContent].includes(content);
  if (content && !isKnown) element.setAttribute("aria-description", content);
  else element.removeAttribute("aria-description");
  if (owner === element) hide();
}

export function setUpHints(): void {
  document.body.append(box);
  document.addEventListener("pointerover", ({ target, pointerType }) => {
    if (pointerType !== "touch") follow(target);
  });
  document.documentElement.addEventListener("pointerleave", hide);
  document.addEventListener("focusin", ({ target }) => {
    if (document.documentElement.classList.contains("keys")) follow(target);
  });
  for (const event of ["pointerdown", "keydown", "scroll", "blur"]) {
    window.addEventListener(event, hide, true);
  }
}

function follow(target: EventTarget | null): void {
  const element = target instanceof Element ? target.closest("[data-hint]") : null;
  if (element && element === owner) return;
  hide();
  if (!element) return;
  owner = element;
  timer = window.setTimeout(show, DELAY);
}

function show(): void {
  // The list says more than the hint.
  if (!owner?.isConnected || owner.matches("[aria-expanded=true]")) return;
  box.textContent = (owner as HTMLElement).dataset.hint ?? "";
  const place = owner.getBoundingClientRect();
  if (owner.hasAttribute("data-hint-right")) putBeside(box, place, 8);
  else put(box, place, 6);
}

function hide(): void {
  window.clearTimeout(timer);
  owner = undefined;
  if (box.matches(":popover-open")) box.hidePopover();
}
