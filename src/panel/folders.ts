import { invoke } from "@tauri-apps/api/core";
import { guard, leave, unsaved } from "./closing";
import { button, el, find } from "./dom";
import { hint } from "./hint";
import { icon, type IconName } from "./icons";
import { step } from "./popup";
import { text } from "./text";
import { workIn } from "./trust";
import type { FolderProblem, Place, Update, Wanted } from "./view";

const dialog = find("folder-dialog", HTMLDialogElement);
const title = el("h2");
title.id = "folder-title";
const help = el("p");

const up = button("", "square", () => {
  if (place?.parent != null) void open(place.parent, place.path);
});
up.append(icon("left"));
up.setAttribute("aria-label", text.folders.up);
hint(up, text.folders.up);
const path = el("input");
path.setAttribute("aria-label", text.folders.path);
path.spellcheck = false;
const way = el("form", "way", up, path);

const list = el("ul", "folders");
list.setAttribute("aria-label", text.folders.list);
const problem = el("p", "problem");
problem.setAttribute("role", "alert");

const name = el("input");
name.id = "new-folder-name";
name.maxLength = 120;
const label = el("label", "", text.folders.name);
label.htmlFor = name.id;
const create = el("form", "field new-folder", label, name, el("button", "", text.folders.create));

const choose = button(text.folders.choose, "primary", () => {
  if (!place?.path) return;
  if (take) return choosePath(place.path);
  void workIn(place.path).then((isDone) => isDone && dialog.close(), complain);
});
const add = button(text.folders.add, "end", () => {
  create.hidden = !create.hidden;
  if (!create.hidden) name.focus();
});
const cancel = button(text.cancel, "", () => leave(dialog));

dialog.append(
  title,
  help,
  way,
  list,
  problem,
  create,
  el("div", "buttons", choose, cancel, add),
);

guard(dialog, () => unsaved(!create.hidden && name.value.trim() !== ""));

/** The one that the user looks into. */
let place: Place | undefined;
let tab: number | undefined;
let chosen: string | null = null;
let wanted: Wanted = "folders";
/** The user stays in this folder. It is empty until the app has said its whole path. */
let root: string | null = null;
/** Gets the path that the user has chosen. Without it, the shown team goes to a folder. */
let take: ((path: string | undefined) => void) | undefined;
/** Answers to older questions do not count any more. */
let request = 0;

/** Knows where to begin, and that this is about the shown tab. */
export function followFolder(update: Update): void {
  if (update.tab !== tab && !take) dialog.close();
  tab = update.tab;
  chosen = update.folder?.path ?? null;
}

/** Lets the user look for any folder for the shown team. */
export function browse(): void {
  take = undefined;
  root = null;
  // The folder of the team may be gone.
  void show("folders", chosen).then(() => {
    if (!place) void open(null);
  });
}

/** Lets the user look for a folder. Returns its path, or nothing if they change their mind. */
export function browseFolder(first: string | null): Promise<string | undefined> {
  return new Promise((resolve) => {
    take = resolve;
    root = null;
    void show("folders", first).then(() => {
      if (!place) void open(null);
    });
  });
}

/** Lets the user look for a file. Returns its path, or nothing if they change their mind. */
export function browseFiles(kind: Exclude<Wanted, "folders">, first: string | null): Promise<string | undefined> {
  return new Promise((resolve) => {
    take = resolve;
    root = null;
    void show(kind, first);
  });
}

/** Lets the user look for a file to see, only in this folder. */
export function browseInside(folder: string): Promise<string | undefined> {
  return new Promise((resolve) => {
    take = resolve;
    root = "";
    void show("files", folder);
  });
}

function show(kind: Wanted, first: string | null): Promise<void> {
  wanted = kind;
  const [sign, label, about] = {
    folders: ["folder", text.chooseFolder, text.folders.help],
    pictures: ["picture", text.folders.picture, text.folders.pictureHelp],
    files: ["attach", text.folders.file, text.folders.fileHelp],
  }[kind] as [IconName, string, string];
  title.replaceChildren(...(root !== null ? [icon("read"), text.preview.look] : [icon(sign), label]));
  help.textContent = root !== null ? text.preview.lookHelp : about;
  path.readOnly = root !== null;
  choose.hidden = add.hidden = kind !== "folders";
  place = undefined;
  list.replaceChildren();
  create.hidden = true;
  name.value = "";
  if (!dialog.open) dialog.showModal();
  return open(first);
}

function choosePath(path: string): void {
  take?.(path);
  take = undefined;
  dialog.close();
}

/** Without a path, it is the home folder. Afterwards the user is at `from`, if it is there. */
async function open(next: string | null, from?: string): Promise<void> {
  const id = ++request;
  let found: Place;
  try {
    found = await invoke<Place>("look_into", { path: next, kind: wanted });
  } catch (error) {
    if (id === request) complain(error);
    return;
  }
  if (id !== request) return;
  // For example because of a link in the folder.
  if (root && !found.path.startsWith(root)) return complain("no_access");
  if (root === "") root = found.path;
  place = found;
  problem.textContent = "";
  path.value = place.path;
  // Everything else is none of the business of a preview.
  up.disabled = place.parent === null || place.path === root;
  choose.disabled = add.disabled = place.path === "";
  if (add.disabled) create.hidden = true;
  const rows = place.folders.map((folder) => {
    const row = button("", "folder", () => void open(folder.path));
    row.append(icon("folder"), el("span", "", folder.name));
    row.tabIndex = -1;
    return el("li", "", row);
  });
  rows.push(
    ...place.files.map((file) => {
      const row = button("", "folder file", () => choosePath(file.path));
      row.append(icon(wanted === "pictures" ? "picture" : "file"), el("span", "", file.name));
      row.tabIndex = -1;
      return el("li", "", row);
    }),
  );
  list.replaceChildren(...rows);
  if (rows.length === 0) list.append(el("li", "quiet", text.folders[wanted === "folders" ? "none" : wanted === "pictures" ? "nothing" : "noFiles"]));
  const at = Math.max(0, place.folders.findIndex((folder) => folder.path === from));
  const first = buttons()[at];
  if (first) first.tabIndex = 0;
  (first ?? (choose.disabled || choose.hidden ? path : choose)).focus();
  if (!from) list.scrollTop = 0;
}

function complain(error: unknown): void {
  problem.textContent = text.folders.problems[error as FolderProblem] ?? text.folders.problems.failed;
}

function buttons(): HTMLButtonElement[] {
  return [...list.querySelectorAll("button")];
}

list.addEventListener("keydown", (event) => {
  if (event.key === "Backspace" || event.key === "ArrowLeft") {
    up.click();
  } else if (event.key === "ArrowRight") {
    const row = event.target as HTMLElement;
    // It leads into a folder, and a file has nothing inside.
    if (!row.matches(".file")) row.click();
  } else {
    const all = buttons();
    const at = all.indexOf(event.target as HTMLButtonElement);
    let next = step(event.key, at, all.length);
    if (next === undefined && event.key.length === 1 && event.key !== " " && !event.ctrlKey) {
      // Typing leads to the next folder that begins like this.
      const letter = event.key.toLowerCase();
      const after = [...all.slice(at + 1), ...all.slice(0, at + 1)];
      const match = after.find(({ textContent }) => textContent.toLowerCase().startsWith(letter));
      if (match) next = all.indexOf(match);
    }
    if (next === undefined || !all[next]) return;
    // The Tab key leads to the list only once.
    for (const other of all) other.tabIndex = other === all[next] ? 0 : -1;
    all[next]!.focus();
  }
  event.preventDefault();
});
way.addEventListener("submit", (event) => {
  event.preventDefault();
  if (root === null) void open(path.value.trim());
});
create.addEventListener("submit", (event) => {
  event.preventDefault();
  if (!place) return;
  const { path: inside } = place;
  invoke<string>("create_folder", { inside, name: name.value.trim() }).then((made) => {
    name.value = "";
    create.hidden = true;
    void open(made);
  }, complain);
});
dialog.addEventListener("close", () => {
  request += 1;
  take?.(undefined);
  take = undefined;
});
