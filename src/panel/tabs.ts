import { invoke } from "@tauri-apps/api/core";
import { bots, closedTabs, tell } from "./cast";
import { guard, leave, unsaved } from "./closing";
import { button, el, find } from "./dom";
import { hint } from "./hint";
import { icon } from "./icons";
import { Popup, step, type Place } from "./popup";
import { text } from "./text";
import type { Tab, Update } from "./view";

const list = find("chats", HTMLElement);
const add = find("add-tab", HTMLButtonElement);
const all = find("all-tabs", HTMLButtonElement);
const dialog = find("tab-dialog", HTMLDialogElement);
/** What can be done with a tab, or the list of all tabs. */
const menu = el("div", "options");
menu.popover = "manual";
menu.setAttribute("role", "menu");
let opener: HTMLElement | undefined;
const popup = new Popup(menu, () => opener?.setAttribute("aria-expanded", "false"));

let tabs: Tab[] = [];
let current: number | undefined;
let drawn = "";
/** Asks whether to forget the conversation that the user looks at. */
let clear = (): void => {};

/** The conversations of the team, like the tabs of a browser. */
export function setUpTabs(clearTalk: () => void): void {
  clear = clearTalk;
  list.setAttribute("aria-label", text.tabs.label);
  add.append(icon("plus"));
  add.setAttribute("aria-label", text.tabs.add);
  hint(add, `${text.tabs.add} (Ctrl+T)`);
  add.addEventListener("click", addTab);
  all.append(icon("down"));
  all.setAttribute("aria-label", text.tabs.all);
  hint(all, text.tabs.all);
  all.addEventListener("click", () => (popup.isOpen ? popup.close() : showAll()));
  document.body.append(menu);

  list.addEventListener("keydown", moveInStrip);
  list.addEventListener("wheel", (event) => {
    if (event.deltaX || !event.deltaY) return;
    event.preventDefault();
    list.scrollLeft += event.deltaY;
  });
  // Before the menu for texts, which would only take it away.
  list.addEventListener("contextmenu", (event) => {
    const tab = tabAt(event.target);
    if (!tab || tab.card !== null) return;
    event.preventDefault();
    event.stopPropagation();
    const { clientX: x, clientY: y } = event;
    const element = event.target as HTMLElement;
    showMenu(tab, x || y ? { left: x, top: y, bottom: y } : element.getBoundingClientRect());
  });
  menu.addEventListener("keydown", moveInMenu);
  document.addEventListener("keydown", useShortcut);
  new ResizeObserver(showOverflow).observe(list);
}

export function addTab(): void {
  void tell("add_tab");
}

/** What the panel calls it. */
export function labelOf({ name, title }: Pick<Tab, "name" | "title">): string {
  return name || title || text.tabs.empty;
}

export function currentTab(): Tab | undefined {
  return tabs.find(({ id }) => id === current);
}

function stateOf({ waiting, busy, news }: Tab): "waiting" | "busy" | "news" | "" {
  return waiting ? "waiting" : busy ? "busy" : news ? "news" : "";
}

export function showTabs(update: Update): void {
  const content = JSON.stringify([update.tabs, update.tab, update.shelved]);
  // Not every time, because the user may be pressing one.
  if (content === drawn) return;
  drawn = content;
  if (update.tab !== current) dialog.close();
  const hadFocus = list.contains(document.activeElement);
  const { scrollLeft } = list;
  popup.close();
  // Those about cards are on the board, apart from the one that the user looks at.
  tabs = update.tabs.filter(({ id, card }) => card === null || id === update.tab);
  current = update.tab;
  list.replaceChildren(...tabs.map(draw));
  list.scrollLeft = scrollLeft;
  const shown = list.querySelector<HTMLElement>("[aria-selected=true]");
  shown?.parentElement!.scrollIntoView({ block: "nearest", inline: "nearest" });
  if (hadFocus) shown?.focus();
  showOverflow();
}

function draw(tab: Tab): HTMLElement {
  const isShown = tab.id === current;
  const label = labelOf(tab);
  const open = button("", "open", () => select(tab.id));
  open.setAttribute("role", "tab");
  open.setAttribute("aria-selected", String(isShown));
  open.setAttribute("aria-controls", "talk");
  open.tabIndex = isShown ? 0 : -1;
  open.append(...marks(tab), ...(tab.card === null ? [] : [icon("board")]), el("span", "", label));
  hint(open, tab.folder ? `${label}\n${tab.folder}` : label);
  const element = el("div", isShown ? "tab shown" : "tab", open);
  element.setAttribute("role", "presentation");
  element.dataset.tab = String(tab.id);
  if (isShown && tab.card === null) {
    const more = button("", "square more", () => {
      if (popup.isOpen) popup.close();
      else showMenu(tab, more.getBoundingClientRect(), more);
    });
    more.append(icon("other"));
    more.setAttribute("aria-label", text.tabs.more(label));
    more.setAttribute("aria-haspopup", "menu");
    hint(more, text.tabs.more(label));
    element.append(more);
  }
  return element;
}

/** What the user should know about a tab without opening it. */
function marks(tab: Tab): Node[] {
  const marks: Node[] = [];
  const state = stateOf(tab);
  if (state) {
    const mark = el("i", state);
    mark.setAttribute("role", "img");
    mark.setAttribute("aria-label", text.tabs.states[state]);
    marks.push(mark);
  }
  return marks;
}

function select(tab: number): void {
  if (tab !== current) void tell("select_tab", { tab });
}

/** The list helps when the strip is too short for all of them. */
function showOverflow(): void {
  all.hidden = list.scrollWidth <= list.clientWidth && closedTabs() === 0;
}

function tabAt(target: EventTarget | null): Tab | undefined {
  const element = target instanceof Element ? target.closest<HTMLElement>(".tab") : null;
  return tabs.find(({ id }) => String(id) === element?.dataset.tab);
}

function moveInStrip(event: KeyboardEvent): void {
  const tab = tabAt(event.target);
  if (!tab || !(event.target as Element).matches("[role=tab]")) return;
  const at = tabs.indexOf(tab);
  const next = { ArrowLeft: at - 1, ArrowRight: at + 1, Home: 0, End: tabs.length - 1 }[event.key];
  if (next !== undefined) select(tabs[(next + tabs.length) % tabs.length]!.id);
  else if (event.key === "F2" && tab.card === null) rename(tab);
  else if (event.key === "Delete" && tab.card === null) remove(tab);
  else return;
  event.preventDefault();
}

function useShortcut(event: KeyboardEvent): void {
  if (!event.ctrlKey || event.altKey || event.metaKey) return;
  if (document.querySelector("dialog[open]")) return;
  if (event.key === "Tab") {
    const at = tabs.findIndex(({ id }) => id === current) + (event.shiftKey ? -1 : 1);
    const next = tabs[(at + tabs.length) % tabs.length];
    if (next) select(next.id);
  } else if (event.key.toLowerCase() === "t" && !event.shiftKey) {
    if (!event.repeat) addTab();
  } else return;
  event.preventDefault();
}

function showMenu(tab: Tab, place: Place, owner?: HTMLElement): void {
  const isShown = tab.id === current;
  const act = (label: string, run: () => void, obstacle = "") => {
    const item = button(label, "option", () => {
      popup.close();
      run();
    });
    item.setAttribute("role", "menuitem");
    item.disabled = obstacle !== "";
    hint(item, obstacle);
    return item;
  };
  const busy = tab.busy ? text.tabs.busy : "";
  const items = [act(text.tabs.rename, () => rename(tab))];
  if (isShown) items.push(act(text.tabs.clear, clear, tab.empty ? text.tabs.nothing : busy));
  items.push(act(text.tabs.remove, () => remove(tab), busy));
  open(items, place, text.tabs.more(labelOf(tab)), owner);
}

function showAll(): void {
  const items = tabs.map((tab) => {
    const item = button("", "option", () => {
      popup.close();
      select(tab.id);
    });
    item.setAttribute("role", "menuitemradio");
    item.setAttribute("aria-checked", String(tab.id === current));
    const about = el("span", "", el("b", "", labelOf(tab)), el("small", "", tab.folder ?? ""));
    item.append(about, el("span", "marks", ...marks(tab)));
    return item;
  });
  if (closedTabs() > 0) {
    const item = button(text.tabs.openClosed(closedTabs()), "option", () => {
      popup.close();
      void invoke("bring_back_tabs");
    });
    item.setAttribute("role", "menuitem");
    items.push(item);
  }
  open(items, all.getBoundingClientRect(), text.tabs.all, all);
}

function open(items: HTMLButtonElement[], place: Place, label: string, owner?: HTMLElement): void {
  opener = owner;
  menu.setAttribute("aria-label", label);
  menu.replaceChildren(...items);
  popup.open(place, owner);
  owner?.setAttribute("aria-expanded", "true");
  (items.find((item) => item.ariaChecked === "true") ?? items.find((item) => !item.disabled))?.focus();
}

function moveInMenu(event: KeyboardEvent): void {
  const items = [...menu.children].filter((item) => !item.matches(":disabled")) as HTMLElement[];
  const next = step(event.key, items.indexOf(document.activeElement as HTMLElement), items.length);
  if (next !== undefined) items[next]?.focus();
  else if (event.key === "Escape" || event.key === "Tab") {
    popup.close();
    (opener ?? list.querySelector<HTMLElement>("[aria-selected=true]"))?.focus();
  } else return;
  event.preventDefault();
}

/** Gives the tab a name of its own. Without one, it shows how it begins. */
export function rename(tab: Tab): void {
  const title = el("h2", "", icon("edit"), text.tabs.rename);
  title.id = "tab-title";
  const name = el("input");
  name.id = "tab-name";
  name.maxLength = 32;
  name.value = tab.name;
  name.placeholder = tab.title || text.tabs.empty;
  const label = el("label", "", text.tabs.name);
  label.htmlFor = name.id;
  const form = el(
    "form",
    "",
    title,
    el("div", "field", label, name),
    el(
      "div",
      "buttons",
      el("button", "primary", text.save),
      button(text.cancel, "", () => leave(dialog)),
    ),
  );
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    void tell("rename_tab", { tab: tab.id, name: name.value });
    dialog.close();
  });
  guard(dialog, () => unsaved(name.value.trim() !== tab.name));
  dialog.replaceChildren(form);
  dialog.showModal();
  name.select();
}

/** Nothing is lost with an empty tab, so only the others need a question. */
export function remove(tab: Tab): void {
  if (tab.busy) return;
  const act = () => void tell("remove_tab", { tab: tab.id });
  if (tab.empty) return act();
  guard(dialog);
  const title = el("h2", "", icon("warning"), text.tabs.removeTitle(labelOf(tab)));
  title.id = "tab-title";
  const engines = new Set(bots().map(({ engine }) => engine));
  const notes = [text.tabs.removeHelp];
  const forget = (["opencode", "codex"] as const).filter((engine) => engines.has(engine));
  notes.push(...forget.map((engine) => text.tabs.forgets(text.engines[engine])));
  if (engines.has("claude") || engines.has("antigravity")) notes.push(text.tabs.keeps);
  const stay = button(text.cancel, "primary", () => dialog.close());
  const agree = button(text.tabs.remove, "", () => {
    act();
    dialog.close();
  });
  dialog.replaceChildren(
    title,
    ...notes.map((note) => el("p", "", note)),
    el("div", "buttons", stay, agree),
  );
  dialog.showModal();
  stay.focus();
}
