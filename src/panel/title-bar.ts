import { invoke } from "@tauri-apps/api/core";
import { topDialog } from "./closing";
import { button, el, keepFocus } from "./dom";
import { icon } from "./icons";
import { settings } from "./own";
import { text } from "./text";

/** See src-tauri/src/windows.rs. */
type Action = "move" | "menu" | "minimize" | "maximize" | "close";

/** What lies on the bar and can be used by itself. */
const CONTROLS = "button, input, a, [role=combobox]";
/** How high the bar is, also behind an open dialog. */
const HEIGHT = 54;
/** So many pixels make a click into dragging. */
const STILL = 4;

const act = (action: Action) => void invoke("act_on_panel", { action });
const maximize = button("", "square", () => act("maximize"));
const buttons = el("div", "", make("minimize"), maximize, make("close"));
buttons.id = "window";

/** On Linux the header of the page is the title bar. The other systems have their own above the page. */
export function setUpTitleBar(): void {
  if (settings.system[0] !== "linux") return;
  document.documentElement.classList.add("own-bar");
  // The keyboard has the shortcuts of the desktop.
  for (const button of buttons.querySelectorAll("button")) button.tabIndex = -1;
  keepFocus(buttons);
  place();
  followDialogs();
  followMouse();
  void showSize();
  window.addEventListener("resize", () => void showSize());
}

function make(action: "minimize" | "close"): HTMLButtonElement {
  const made = button("", "square", () => act(action));
  made.append(icon(action));
  made.setAttribute("aria-label", text.window[action]);
  return made;
}

async function showSize(): Promise<void> {
  const state = (await invoke<boolean>("is_maximized")) ? "restore" : "maximize";
  if (maximize.dataset.state === state) return;
  maximize.dataset.state = state;
  maximize.replaceChildren(icon(state));
  maximize.setAttribute("aria-label", text.window[state]);
}

/** Nothing outside of an open dialog can be used, so the buttons move into it. */
function followDialogs(): void {
  // Who is on top is known by then, see setUpClosing.
  new MutationObserver(place).observe(document.body, { attributeFilter: ["open"], subtree: true });
  // A dialog that shows something else has thrown them away.
  new MutationObserver(() => {
    if (!buttons.isConnected) place();
  }).observe(document.body, { childList: true, subtree: true });
}

function place(): void {
  const host = topDialog() ?? document.body;
  if (buttons.parentElement !== host) host.append(buttons);
}

function followMouse(): void {
  let start: PointerEvent | undefined;
  document.addEventListener("mousedown", (event) => {
    // Neither selects a text nor takes the focus from the message.
    if (isBar(event)) event.preventDefault();
  });
  document.addEventListener("pointerdown", (event) => {
    start = event.button === 0 && isBar(event) ? event : undefined;
  });
  document.addEventListener("pointermove", (event) => {
    if (!start || Math.hypot(event.x - start.x, event.y - start.y) < STILL) return;
    // From here on it is up to the desktop, and no event says when the button is up again.
    start = undefined;
    if (event.buttons & 1) act("move");
  });
  document.addEventListener("pointerup", () => (start = undefined));
  document.addEventListener("dblclick", (event) => {
    if (isBar(event)) act("maximize");
  });
  document.addEventListener("contextmenu", (event) => {
    if (isBar(event)) act("menu");
  });
}

/** Whether it is an empty place of the bar. */
function isBar({ target, x, y }: MouseEvent): boolean {
  if (!(target instanceof Element)) return false;
  if (target instanceof HTMLDialogElement) {
    // What is around a dialog belongs to it as well.
    const { left, right, top } = target.getBoundingClientRect();
    return y < HEIGHT && (y < top || x < left || x > right);
  }
  return target.closest("[data-bar]") !== null && !target.closest(CONTROLS);
}
