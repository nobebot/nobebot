import { button, el, find } from "./dom";
import { text } from "./text";

/** What to ask before a dialog closes. */
export interface Question {
  about: string;
  stay: string;
  leave: string;
  /** Instead of closing at once. */
  act?: () => void;
}

/** So many pixels make a click into dragging. */
const STILL = 4;
/** It fills the window, so nothing is beside it. */
const settings = find("settings", HTMLDialogElement);
/** The open dialogs, the one on top last. */
let opened: HTMLDialogElement[] = [];
const guards = new WeakMap<HTMLDialogElement, () => Question | undefined>();

/**
 * Lets the user close every dialog with a click beside it or with Escape. That never agrees to
 * anything: whoever has asked something gets a "no", or asks again later.
 */
export function setUpClosing(): void {
  new MutationObserver((changes) => {
    for (const { target } of changes) {
      if (!(target instanceof HTMLDialogElement)) continue;
      opened = opened.filter((dialog) => dialog !== target);
      if (target.open) opened.push(target);
      else endQuestion(target);
    }
  }).observe(document.body, { attributeFilter: ["open"], subtree: true });
  followClicks();
  document.addEventListener("keydown", (event) => {
    const dialog = topDialog();
    // Whatever is open inside of the dialog has taken the key already.
    if (event.key !== "Escape" || event.defaultPrevented || event.isComposing || !dialog) return;
    // One press closes one dialog, however long it takes.
    if (dialog === settings && !event.repeat) return;
    event.preventDefault();
    if (event.repeat) return;
    if (questionIn(dialog)) endQuestion(dialog, true);
    else leave(dialog);
  });
  // The system may have other ways to say the same.
  document.addEventListener("cancel", (event) => {
    const { target } = event;
    if (!(target instanceof HTMLDialogElement) || target === settings) return;
    event.preventDefault();
    leave(target);
  }, true);
}

export function topDialog(): HTMLDialogElement | undefined {
  return opened.at(-1);
}

/** `ask` says what would get lost if the dialog closed now. Without it, nothing would. */
export function guard(dialog: HTMLDialogElement, ask?: () => Question | undefined): void {
  if (ask) guards.set(dialog, ask);
  else guards.delete(dialog);
}

/** The usual question for `guard`. */
export function unsaved(isChanged: boolean): Question | undefined {
  return isChanged ? text.unsaved : undefined;
}

/** Closes the dialog, but asks first if the user would lose something. */
export function leave(dialog: HTMLDialogElement): void {
  if (!dialog.open) return;
  const asked = questionIn(dialog);
  if (asked) return asked.querySelector("button")!.focus();
  const question = guards.get(dialog)?.();
  if (!question) return dialog.close();
  ask(dialog, question);
}

function questionIn(dialog: HTMLDialogElement): HTMLElement | null {
  return dialog.querySelector(".leaving");
}

/** In place of the buttons, so that nobody has to look for it. */
function ask(dialog: HTMLDialogElement, { about, stay, leave: go, act }: Question): void {
  const buttons = dialog.querySelector<HTMLElement>(".buttons")!;
  const before = document.activeElement;
  const box = el(
    "div",
    "buttons leaving",
    el("p", "", about),
    button(stay, "primary", () => endQuestion(dialog, true)),
    button(go, "danger", () => {
      endQuestion(dialog);
      if (act) act();
      else dialog.close();
    }),
  );
  box.setAttribute("role", "group");
  box.setAttribute("aria-label", about);
  box.addEventListener("end", () => {
    if (before instanceof HTMLElement && before.isConnected) before.focus();
  });
  buttons.classList.add("covered");
  buttons.after(box);
  box.querySelector("button")!.focus();
}

function endQuestion(dialog: HTMLDialogElement, isBack = false): void {
  const box = questionIn(dialog);
  if (!box) return;
  box.previousElementSibling?.classList.remove("covered");
  box.remove();
  if (isBack) box.dispatchEvent(new Event("end"));
}

function followClicks(): void {
  let start: PointerEvent | undefined;
  // Before a list that is open notices the click, because then it is only about the list.
  window.addEventListener(
    "pointerdown",
    (event) => {
      const isFree = document.querySelector("[popover]:popover-open:not(.hint)") === null;
      start = event.button === 0 && isFree && isBeside(event) ? event : undefined;
    },
    true,
  );
  // Text that is selected can end beside the dialog, and the window is dragged there.
  window.addEventListener("pointermove", ({ x, y }) => {
    if (start && Math.hypot(x - start.x, y - start.y) >= STILL) start = undefined;
  }, true);
  document.addEventListener("click", (event) => {
    const isClick = start?.target === event.target && isBeside(event);
    start = undefined;
    if (isClick) leave(event.target as HTMLDialogElement);
  });
  // Back to what the user was writing.
  document.addEventListener("focusin", ({ target }) => {
    const dialog = topDialog();
    const box = dialog && questionIn(dialog);
    if (box && target instanceof HTMLElement && target.matches("input, textarea") && !box.contains(target)) endQuestion(dialog);
  });
}

/** Whether it is on what is around a dialog, which belongs to the dialog as well. */
function isBeside({ target, x, y }: MouseEvent): boolean {
  if (!(target instanceof HTMLDialogElement) || target === settings) return false;
  const { left, right, top, bottom } = target.getBoundingClientRect();
  return x < left || x > right || y < top || y > bottom;
}
