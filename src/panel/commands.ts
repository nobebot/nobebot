import { showBot } from "./bot";
import { bots, partner, tell } from "./cast";
import { button, el, find } from "./dom";
import { shortcuts } from "./keys";
import { chooseFolder } from "./known-folders";
import { openModels } from "./models";
import { lookAround } from "./preview";
import { Popup, step } from "./popup";
import { showSettings } from "./settings";
import { addTab, currentTab, rename } from "./tabs";
import { language, simplify, text } from "./text";
import { askToUndo } from "./undo";
import type { Update } from "./view";
import { showView } from "./views";

/** In Polish and in English. Both always work, whatever the panel speaks. */
const NAMES = {
  new: ["nowa", "new"],
  clear: ["wyczyść", "clear"],
  compact: ["kompaktuj", "compact"],
  stop: ["stop", "stop"],
  undo: ["cofnij", "undo"],
  changes: ["zmiany", "changes"],
  preview: ["podgląd", "preview"],
  model: ["model", "model"],
  folder: ["folder", "folder"],
  rename: ["nazwa", "rename"],
  settings: ["ustawienia", "settings"],
  help: ["pomoc", "help"],
} as const;
export type CommandId = keyof typeof NAMES;
const IDS = Object.keys(NAMES) as CommandId[];

/** Asks whether to forget the conversation that the user looks at. */
let clear = (): void => {};
let view: Update | undefined;

const message = find("message", HTMLTextAreaElement);
const help = find("help", HTMLDialogElement);
const list = el("div", "options commands");
list.id = "commands";
list.popover = "manual";
list.setAttribute("role", "listbox");
list.setAttribute("aria-label", text.commands.label);
const popup = new Popup(list, () => message.removeAttribute("aria-activedescendant"));
/** The commands in the list, and the one that the user has reached. */
let shown: CommandId[] = [];
let active = 0;
/** The user has closed the list, and goes on writing. */
let isDismissed = false;

const actions: Record<CommandId, (rest: string) => void> = {
  new: addTab,
  clear: () => clear(),
  compact: () => void tell("compact", { talk: view!.talk }),
  stop: () => void tell("stop_agent"),
  undo: () => void askToUndo(null),
  changes: () => showView("changes"),
  preview: () => void lookAround(),
  model: () => {
    showBot(partner() ?? bots()[0]!);
    openModels();
  },
  folder: () => void chooseFolder(),
  rename: (rest) => {
    const tab = currentTab();
    if (tab && rest) void tell("rename_tab", { name: rest });
    else if (tab) rename(tab);
  },
  settings: () => showSettings(),
  help: showHelp,
};

/** Why a command is not possible at the moment. */
function obstacle(id: CommandId): string {
  if (!view) return "";
  const { phase, blocked, changes, team, teams } = view;
  const isBusy = phase !== "ready";
  switch (id) {
    case "clear":
      if (isBusy) return text.tabs.busy;
      return currentTab()?.empty ? text.tabs.nothing : "";
    case "compact":
      if (isBusy) return text.tabs.busy;
      if (blocked) return text.commands.sameFolder;
      return view.items.length === 0 || !view.folder?.ready ? text.tabs.nothing : "";
    case "preview":
      return view.folder ? "" : text.preview.noFolder;
    case "stop":
      return isBusy ? "" : text.commands.nobodyWorks;
    case "undo":
      if (isBusy || blocked) return text.undo.whenDone;
      return changes.last_task === null ? text.undo.nothing : "";
    case "model":
      return teams.some((known) => known.id === team && known.busy) ? text.bot.busy : "";
    default:
      return "";
  }
}

/** How the panel calls a command. */
function nameOf(id: CommandId): string {
  return `/${NAMES[id][language === "polish" ? 0 : 1]}`;
}

/** The first word and the rest, if this looks like a command and not like a path. */
function parse(value: string): { word: string; rest: string } | undefined {
  const [, word, rest] = /^\/([\p{L}\p{M}\p{N}_-]*)(?:\s([^]*))?$/u.exec(value) ?? [];
  return word === undefined ? undefined : { word: simplify(word), rest: (rest ?? "").trim() };
}

function matches(word: string): CommandId[] {
  const starts = (id: CommandId) => NAMES[id].some((name) => simplify(name).startsWith(word));
  return IDS.filter(starts);
}

function exact(word: string): CommandId | undefined {
  return IDS.find((id) => NAMES[id].some((name) => simplify(name) === word));
}

/** The app takes care of this message itself, and no bot gets to read it. */
export function isCommand(): boolean {
  return parse(message.value) !== undefined;
}

/** Whether the user sees the list, where Enter means what is chosen there. */
export function isChoosingCommand(): boolean {
  return popup.isOpen;
}

export function setUpCommands(clearTalk: () => void): void {
  clear = clearTalk;
  document.body.append(list);
  message.setAttribute("aria-autocomplete", "list");
  message.setAttribute("aria-controls", list.id);
  message.addEventListener("input", suggest);
  message.addEventListener("focus", suggest);
  message.addEventListener("blur", () => popup.close());
  // The focus stays in the field.
  list.addEventListener("pointerdown", (event) => event.preventDefault());
  list.addEventListener("mousedown", (event) => event.preventDefault());
}

export function followCommands(update: Update): void {
  if (view && (view.tab !== update.tab || view.talk !== update.talk)) popup.close();
  view = update;
  if (popup.isOpen) draw();
}

function suggest(): void {
  const command = parse(message.value);
  if (!command) isDismissed = false;
  // After the first word, the user writes down what the command should do.
  const isWriting = !!command && !/\s/.test(message.value);
  if (!isWriting || isDismissed || document.activeElement !== message) return popup.close();
  const before = shown[active];
  shown = matches(command.word);
  active = Math.max(0, message.value === "/" ? 0 : shown.indexOf(before!));
  open();
}

function open(): void {
  draw();
  const place = find("composer", HTMLElement).getBoundingClientRect();
  list.style.width = `${place.width}px`;
  popup.open(place, message);
  reach(active);
}

function draw(): void {
  const rows = shown.map((id, index) => {
    const why = obstacle(id);
    const row = el("div", "option", el("b", "", nameOf(id)), el("span", "", why || text.commands.about[id]));
    row.id = `command-${id}`;
    row.setAttribute("role", "option");
    if (why) row.setAttribute("aria-disabled", "true");
    row.addEventListener("pointermove", () => reach(index));
    row.addEventListener("click", () => act(id, ""));
    return row;
  });
  if (rows.length === 0) {
    const { word } = parse(message.value) ?? { word: "" };
    const note = el("p", "quiet", text.commands.unknown(word));
    note.setAttribute("role", "status");
    list.replaceChildren(note);
  } else {
    list.replaceChildren(...rows);
    reach(active);
  }
}

function reach(index: number): void {
  active = index;
  const rows = [...list.querySelectorAll(".option")];
  rows.forEach((row, at) => {
    row.classList.toggle("active", at === index);
    row.setAttribute("aria-selected", String(at === index));
  });
  const row = rows[index];
  if (!row) return message.removeAttribute("aria-activedescendant");
  message.setAttribute("aria-activedescendant", row.id);
  row.scrollIntoView({ block: "nearest" });
}

/** The keys for the list. Says whether the field should do nothing else. */
export function pressInCommands({ key, shiftKey }: KeyboardEvent): boolean {
  if (!popup.isOpen) return false;
  const next = ["ArrowUp", "ArrowDown"].includes(key) ? step(key, active, shown.length) : undefined;
  if (next !== undefined) reach(next);
  else if (key === "Escape") {
    isDismissed = true;
    popup.close();
  } else if (key === "Tab" && !shiftKey && shown[active]) complete(nameOf(shown[active]));
  else return false;
  return true;
}

function complete(name: string): void {
  message.value = `${name} `;
  message.dispatchEvent(new InputEvent("input", { bubbles: true }));
}

/** Does what the user has written, which has to be a command. */
export function runCommand(): void {
  const { word, rest } = parse(message.value)!;
  // Only what is in the list can be cut short, because the user sees what it is.
  const id = popup.isOpen ? shown[active] : exact(word);
  if (id && word) return act(id, rest);
  // There is nothing to do, but the user should see why.
  shown = matches(word);
  active = 0;
  open();
}

function act(id: CommandId, rest: string): void {
  if (obstacle(id)) {
    shown = [id];
    active = 0;
    return open();
  }
  popup.close();
  message.value = "";
  message.dispatchEvent(new InputEvent("input", { bubbles: true }));
  actions[id](rest);
}

function showHelp(): void {
  const title = el("h2", "", text.commands.helpTitle);
  title.id = "help-title";
  const table = (rows: [string, string][]) =>
    el("dl", "keys-and-words", ...rows.flatMap(([name, about]) => [el("dt", "", name), el("dd", "", about)]));
  const close = button(text.changes.close, "primary", () => help.close());
  const sheet = el(
    "div",
    "sheet",
    title,
    el("p", "", text.commands.help),
    table(IDS.map((id) => [nameOf(id), text.commands.about[id]])),
    ...shortcuts().flatMap(({ title, keys }) => [el("h3", "", title), table(keys)]),
  );
  sheet.tabIndex = 0;
  help.replaceChildren(sheet, el("div", "buttons", close));
  help.showModal();
  sheet.scrollTop = 0;
  close.focus();
}
