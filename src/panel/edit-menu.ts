import { button, el } from "./dom";
import { Popup, step } from "./popup";
import { text } from "./text";

const menu = el("div", "options");
menu.popover = "manual";
menu.setAttribute("role", "menu");
menu.setAttribute("aria-label", text.edit.label);
const popup = new Popup(menu, () => menu.remove());
/** Where the focus was before. */
let back: HTMLElement | undefined;

/** The right mouse button: what can be done with a text. Nothing else has a menu. */
export function setUpEditMenu(): void {
  document.addEventListener("contextmenu", (event) => {
    event.preventDefault();
    const { target, clientX, clientY } = event;
    if (!(target instanceof Element) || menu.contains(target)) return;
    show(target, clientX, clientY);
  });
  menu.addEventListener("keydown", (event) => {
    const items = [...menu.children] as HTMLElement[];
    const next = step(event.key, items.indexOf(document.activeElement as HTMLElement), items.length);
    if (next !== undefined) items[next]!.focus();
    else if (event.key === "Escape" || event.key === "Tab") {
      popup.close();
      back?.focus();
    } else return;
    event.preventDefault();
  });
}

function show(target: Element, x: number, y: number): void {
  popup.close();
  const field = target.closest<HTMLInputElement | HTMLTextAreaElement>("textarea, input:not([type])");
  const selection = getSelection();
  const isWriting = field !== null && !field.disabled;
  const hasText = field
    ? field.selectionStart !== field.selectionEnd
    : selection?.isCollapsed === false && selection.containsNode(target, true);
  // Restored first, because the menu takes the focus.
  const range = !field && hasText ? selection!.getRangeAt(0).cloneRange() : undefined;
  back = document.activeElement instanceof HTMLElement ? document.activeElement : undefined;
  const act = (run: () => unknown) => () => {
    popup.close();
    if (field) field.focus();
    if (range) {
      selection!.removeAllRanges();
      selection!.addRange(range);
    }
    run();
  };
  const command = (name: string) => act(() => document.execCommand(name));
  const items: HTMLElement[] = [];
  if (isWriting && hasText) items.push(button(text.edit.cut, "option", command("cut")));
  if (hasText) items.push(button(text.edit.copy, "option", command("copy")));
  if (isWriting) items.push(button(text.edit.paste, "option", act(paste)));
  if (isWriting && field.value) items.push(button(text.edit.selectAll, "option", command("selectAll")));
  if (items.length === 0) return;
  for (const item of items) item.setAttribute("role", "menuitem");
  menu.replaceChildren(...items);
  // Nothing outside of an open dialog can be used.
  (target.closest("dialog") ?? document.body).append(menu);
  // The keyboard can open it as well, and then there is no mouse.
  const box = target.getBoundingClientRect();
  const place = x || y ? { left: x, top: y, bottom: y } : { left: box.left, top: box.top, bottom: box.bottom };
  popup.open(place);
  items[0]!.focus();
}

/** The only place where the panel reads the clipboard, and only after a click here. */
async function paste(): Promise<void> {
  // Only WebKit on Linux allows this.
  if (document.execCommand("paste")) return;
  try {
    const content = await navigator.clipboard.readText();
    document.execCommand("insertText", false, content);
  } catch {
    // There is no text in it, or the user did not agree when the system asked.
  }
}
