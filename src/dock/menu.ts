import { invoke } from "@tauri-apps/api/core";

import { button, el } from "../panel/dom";
import { icon, type IconName } from "../panel/icons";
import { step } from "../panel/popup";

/** Matches `MenuView` in src-tauri/src/menu.rs. */
interface Menu {
  label: string;
  open: string;
  quit: string;
}

/** The menu for the right mouse button. */
export async function drawMenu(close: () => void): Promise<HTMLElement> {
  const menu = await invoke<Menu>("bot_menu");
  const box = el("div", "menu");
  box.setAttribute("role", "menu");
  box.setAttribute("aria-label", menu.label);
  box.addEventListener("keydown", (event) => {
    const items = [...box.children] as HTMLElement[];
    const next = step(event.key, items.indexOf(document.activeElement as HTMLElement), items.length);
    if (next === undefined) return;
    event.preventDefault();
    items[next]!.focus();
  });

  const leave = (command: string) => {
    close();
    void invoke(command);
  };
  box.append(
    item(menu.open, "send", () => leave("open_panel")),
    item(menu.quit, "power", () => leave("quit_app")),
  );
  return box;
}

function item(label: string, name: IconName, act: () => void): HTMLElement {
  const element = button("", "", act);
  element.append(icon(name), el("span", "", label));
  element.setAttribute("role", "menuitem");
  return element;
}
