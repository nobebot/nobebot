import { invoke } from "@tauri-apps/api/core";
import { accessOf, limitOf } from "./access";
import { el, find } from "./dom";
import { hint } from "./hint";
import { icon } from "./icons";
import { pickFolder } from "./picker";
import { Popup, step } from "./popup";
import { text } from "./text";
import { workIn } from "./trust";
import type { FolderProblem, KnownFolder, Update } from "./view";

/** The button that says where the team works. The list opens below it. */
const owner = find("folder", HTMLButtonElement);
const box = el("div", "options drop");
box.id = "folder-list";
box.popover = "manual";

const search = el("input");
search.type = "text";
search.placeholder = text.known.search;
search.autocomplete = "off";
search.spellcheck = false;
search.setAttribute("aria-label", text.known.search);
search.setAttribute("role", "combobox");
search.setAttribute("aria-expanded", "true");
search.setAttribute("aria-controls", "folder-options");
search.setAttribute("aria-autocomplete", "list");
const problem = el("p", "problem");
problem.setAttribute("role", "alert");
const nothing = el("p", "quiet", text.known.nothing);
const recent = el("div", "recent");
recent.setAttribute("role", "presentation");
const other = el("div", "option other", icon("folder"), el("span", "", text.known.other));
other.id = "folder-other";
other.setAttribute("role", "option");
const list = el("div", "", recent, other);
list.id = "folder-options";
list.setAttribute("role", "listbox");
list.setAttribute("aria-label", text.known.list);
box.append(el("label", "seek", icon("search"), search), problem, nothing, list);
owner.after(box);
owner.setAttribute("aria-haspopup", "listbox");
owner.setAttribute("aria-expanded", "false");

const popup = new Popup(box, () => {
  request += 1;
  owner.setAttribute("aria-expanded", "false");
  // Whoever has clicked somewhere else wants to be there.
  if (box.contains(document.activeElement)) owner.focus();
});

let tab: number | undefined;
let current: string | undefined;
let folders: KnownFolder[] = [];
/** The row that the user has reached. The focus stays in the field. */
let active: HTMLElement | undefined;
/** Answers to older questions do not count any more. */
let request = 0;

/** Knows that this is about the shown tab, and where it works. */
export function followKnownFolders(update: Update): void {
  if (update.tab !== tab) popup.close();
  tab = update.tab;
  current = update.folder?.path;
}

/** Lets the user choose a folder, from those that they have used or any other. */
export async function chooseFolder(): Promise<void> {
  if (popup.isOpen) return popup.close();
  await open("");
}

/** With what went wrong the last time. */
async function open(message: string): Promise<void> {
  const id = ++request;
  const known = await invoke<KnownFolder[]>("known_folders");
  if (id !== request) return;
  // There is nothing to choose from yet.
  if (known.length === 0 && !message) return void lookFurther();
  folders = known;
  search.value = "";
  problem.textContent = message;
  draw();
  popup.open(owner.getBoundingClientRect(), owner);
  owner.setAttribute("aria-expanded", "true");
  search.focus();
  active?.scrollIntoView({ block: "nearest" });
}

function draw(): void {
  const words = search.value.toLowerCase().split(/\s+/).filter(Boolean);
  const found = folders.filter(({ path }) => words.every((word) => path.toLowerCase().includes(word)));
  recent.replaceChildren(...found.map(drawFolder));
  recent.hidden = found.length === 0;
  nothing.hidden = found.length > 0 || folders.length === 0;
  const chosen = words.length === 0 ? recent.querySelector<HTMLElement>('[aria-selected="true"]') : null;
  reach(chosen ?? rows()[0] ?? other);
}

function drawFolder(folder: KnownFolder, index: number): HTMLElement {
  const { path, name, exists } = folder;
  const limit = limitOf(folder);
  const isCurrent = path === current;
  const row = el("div", "option", icon("folder"), el("span", "", el("b", "", name), el("small", "", exists ? limit || path : text.known.gone)));
  hint(row, limit ? `${path}\n${limit}` : path);
  row.id = `folder-option-${index}`;
  row.dataset.path = path;
  row.setAttribute("role", "option");
  row.setAttribute("aria-selected", String(isCurrent));
  if (!exists) row.setAttribute("aria-disabled", "true");
  if (isCurrent) row.append(icon("done"));
  const access = accessOf(folder, `folder-list-access-${index}`, () => void again(path), () => (problem.textContent = text.access.failed));
  if (access) row.append(access.element);
  return row;
}

/** What holds in one folder can depend on another one. The user stays where they are. */
async function again(path: string): Promise<void> {
  const id = ++request;
  const known = await invoke<KnownFolder[]>("known_folders");
  if (id !== request || !popup.isOpen) return;
  folders = known;
  problem.textContent = "";
  draw();
  const row = rows().find((row) => row.dataset.path === path);
  if (row) reach(row);
  search.focus();
}

/** Not the options of the lists in the rows. */
const ROWS = ".recent > .option, .option.other";

function rows(): HTMLElement[] {
  return [...list.querySelectorAll<HTMLElement>(ROWS)];
}

function reach(row: HTMLElement): void {
  active = row;
  for (const each of rows()) each.classList.toggle("active", each === row);
  search.setAttribute("aria-activedescendant", row.id);
}

function choose(row: HTMLElement): void {
  if (row.getAttribute("aria-disabled")) return;
  popup.close();
  const { path } = row.dataset;
  if (path === undefined) void lookFurther();
  else if (path !== current) void workIn(path).catch(complain);
}

function lookFurther(): Promise<void> {
  return pickFolder(current ?? null, complain);
}

/** The list has closed in the meantime. */
function complain(error: unknown): void {
  void open(text.folders.problems[error as FolderProblem] ?? text.folders.problems.failed);
}

function rowOf(target: EventTarget | null): HTMLElement | null {
  return target instanceof Element ? target.closest<HTMLElement>(ROWS) : null;
}

search.addEventListener("input", draw);
search.addEventListener("keydown", (event) => {
  const { key, isComposing } = event;
  if (isComposing) return;
  if (key === "Escape") popup.close();
  else if (key === "Enter" && active) choose(active);
  else if (key === "Tab") {
    // To what the bots may do in the folder, and then out of the list.
    const access = event.shiftKey ? null : active?.querySelector<HTMLElement>(".access button");
    if (!access) return popup.close();
    access.focus();
  }
  else {
    // These two move the cursor in the field.
    if (key === "Home" || key === "End") return;
    const all = rows();
    const next = step(key, active ? all.indexOf(active) : -1, all.length);
    if (next === undefined || !all[next]) return;
    reach(all[next]);
    all[next].scrollIntoView({ block: "nearest" });
  }
  event.preventDefault();
  event.stopPropagation();
});
list.addEventListener("keydown", (event) => {
  // The list of the row has closed itself if this was for it.
  if (event.defaultPrevented) return event.stopPropagation();
  if (event.key !== "Escape" && event.key !== "Tab") return;
  event.preventDefault();
  event.stopPropagation();
  if (event.key === "Tab" && !event.shiftKey) return popup.close();
  search.focus();
});
// The focus stays in the field.
list.addEventListener("mousedown", (event) => event.preventDefault());
list.addEventListener("pointermove", ({ target }) => {
  const row = rowOf(target);
  if (row && row !== active) reach(row);
});
list.addEventListener("click", ({ target }) => {
  const row = rowOf(target);
  const isAccess = target instanceof Element && target.closest(".access");
  if (row && !isAccess) choose(row);
});
