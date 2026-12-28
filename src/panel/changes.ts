import { tell } from "./cast";
import { drawCards, forgetCards, onReveal, revealCard } from "./changed-cards";
import { drawCommits, filterBox, hideCommits, load, setUpCommits } from "./commits";
import { describeLines, drawFiles, drawLines, drawLinesOf, icons } from "./diff";
import { button, el, find, settle } from "./dom";
import { hint } from "./hint";
import { icon } from "./icons";
import { recall, remember } from "./own";
import { drawPreview, isVector, lookAround, stopPreview } from "./preview";
import { isUnchanged, sortCards } from "./project-changes";
import { segments } from "./rows";
import { setCount } from "./side";
import { text } from "./text";
import { askToUndo, closeUndo } from "./undo";
import { teamName } from "./teams";
import type { Card, CardWork, Change, Diff, FolderChange, Update } from "./view";
import { currentView, markView, onView } from "./views";
import { hasOtherTeams, isOnlyTeam, onWhose } from "./whose";

const page = find("page-changes", HTMLElement);
const dialog = find("diff", HTMLDialogElement);
const heading = el("h2");
heading.id = "diff-title";
const content = el("div", "diff");
const undoFile = button("", "undo", () => {
  if (opened?.own) void askToUndo(opened.own, opened.tab);
});
undoFile.append(icon("undo"), text.undo.file);
content.tabIndex = 0;
dialog.append(
  el("header", "", heading, undoFile, button(text.changes.close, "", () => dialog.close())),
  content,
);

/** What the view of its own shows. */
const PARTS = ["cards", "history"] as const;
type Part = (typeof PARTS)[number];
let part: Part = PARTS.find((name) => name === recall("changes-part", sessionStorage)) ?? "cards";
const { cards, history, label } = text.changes.parts;
const choice = segments(label, { cards, history }, part, showPart);
const top = el("div", "changes-bar", choice.element, filterBox);

let view: Update | undefined;
let drawn = "";
let shownTab: number | undefined;
let folder: string | undefined;
/** Everything on the page before the cards. */
let above: Node[] = [];
const nothing = el("p", "quiet", text.changes.empty);
/** A file in the list. */
interface Row extends Change {
  tab: number;
  /** How the tab calls it. Nothing if it is not in its folder. */
  own: string | null;
  load: () => Promise<Diff | null>;
}

/** The file in the dialog, and the tab that knows about it. */
let opened: { path: string; own: string | null; tab: number } | undefined;
/** Whether it shows the file itself, because there are no lines to compare. */
let isPreview = false;
/** Answers to older questions do not count any more. */
let request = 0;
dialog.addEventListener("close", () => {
  if (isPreview) stopPreview();
  isPreview = false;
  opened = undefined;
  request += 1;
});

export function setUpChanges(): void {
  const redraw = () => view && showChanges(view);
  onWhose(redraw);
  onView(() => {
    look();
    redraw();
    // Whoever comes from the conversation about a card wants to see that one first.
    if (currentView() === "changes" && view?.card != null) revealCard(view.card);
  });
  onReveal(() => (part === "cards" ? redraw() : showPart("cards")));
  setUpCommits(() => showPart("cards"));
  window.addEventListener("focus", () => {
    look();
    void load();
  });
}

function showPart(name: Part): void {
  part = name;
  choice.show(name);
  remember("changes-part", name, sessionStorage);
  page.scrollTop = 0;
  if (view) showChanges(view);
}

/** Nobody may have looked at the folder and at the worktrees for a while. */
function look(): void {
  if (currentView() !== "changes" || !view) return;
  void tell("refresh_folder");
  if (view.board) void tell("change_board", { action: { do: "look" } });
}

/**
 * Next to the conversation, it is what has changed since that began, or on the branch of its card. As a view of its
 * own, it is about the project: the folder of the user, and what the cards have changed.
 */
export function showChanges(update: Update): void {
  view = update;
  const { tab, blocked, changes, together, phase, work } = update;
  const isAlone = currentView() === "changes";
  const isOther = folder !== update.board?.folder;
  folder = update.board?.folder;
  if (isOther) forgetCards();
  const own = isOnlyTeam() ? together.files.filter(isOfTeam) : together.files;
  // What is done is not news any more.
  const cards = sortCards(update.board?.cards ?? [], isOnlyTeam() ? update.team : null, null).open;
  const inCards = cards.reduce((sum, { size }) => sum + size.files, 0);
  markView("changes", (isOnlyTeam() ? own.length : together.size.files) + inCards);
  setCount("changes", work ? work.size.files : changes.total);
  if (isAlone && isOther) look();
  // Nobody can write files while others take them back.
  const isBusy = phase !== "ready" || blocked !== null;
  // Not every time, because the user may be pressing one.
  const now = JSON.stringify([tab, isBusy, changes, isAlone ? [update.folder?.path, together, hasOtherTeams(), isOnlyTeam()] : work, isAlone]);
  if (now !== drawn) {
    drawn = now;
    if (tab !== shownTab || isBusy) closeUndo();
    shownTab = tab;
    undoFile.disabled = isBusy;
    hint(undoFile, isBusy ? text.undo.whenDone : "");
    const files = isAlone ? drawFolder(update, own, isBusy) : drawTalk(update, isBusy);
    // It may go on changing while the user looks at it.
    const file = files.find(({ path }) => path === opened?.path);
    if (file) void open(file);
    else if (opened !== undefined) dialog.close();
  }
  const isHistory = isAlone && part === "history";
  page.classList.toggle("history", isHistory);
  filterBox.hidden = !isHistory;
  if (!isHistory) hideCommits();
  // They stay the same elements, because the user may be reading what is in them.
  settle(page, !isAlone ? above : [top, ...(isHistory ? drawCommits(update) : [...above, ...drawCards(update), ...below(update, own)])]);
}

function isOfTeam({ teams }: FolderChange): boolean {
  return teams.some((author) => author.team === view?.team);
}

/** What has changed since the conversation began. */
function drawTalk({ tab, card: id, board, changes, work }: Update, isBusy: boolean): Row[] {
  const card = board?.cards.find((card) => card.id === id);
  const files: Row[] = work
    ? work.files.map((file) => ({ ...file, tab, load: () => tell("card_diff", { tab, card: id, path: file.path }) }))
    : changes.files.map((file) => ({ ...file, tab, own: file.path, load: () => tell("file_changes", { tab, path: file.path }) }));
  above = [
    ...(changes.last_task === null ? [] : [drawTask(changes.last_task, isBusy)]),
    ...(work?.files.length ? [drawTotal(work)] : []),
    drawFiles(files, (file) => void open(file)),
    ...drawNotes(work ? workNotes(work, card) : tabNotes(changes)),
  ];
  return files;
}

/** What is different in the folder of the user. */
function drawFolder({ folder, card, changes, together }: Update, own: FolderChange[], isBusy: boolean): Row[] {
  const { source, size, partial } = together;
  const files: (Row & FolderChange)[] = own.map((file) => {
    const { tab, path } = file;
    return { ...file, load: () => (source === "git" ? tell("uncommitted_diff", { path }) : tell("file_changes", { tab, path })) };
  });
  const missing = size.files - together.files.length;
  const hidden = together.files.length - own.length;
  const notes = [
    source === "looking" ? text.changes.loading : "",
    source === "failed" ? text.changes.project.failed : "",
    missing > 0 ? text.changes.more(missing) : "",
    partial ? text.changes.partial : "",
    hidden > 0 ? text.whose.otherFiles(hidden) : "",
    size.files === 0 ? "" : hasOtherTeams() ? text.whose.help : source === "chats" ? text.changes.help : "",
  ];
  const list = drawFiles(files, (file) => void open(file), hasOtherTeams() ? drawAuthors : undefined);
  const title = el("h3", "", text.changes.project.folder[source === "chats" ? "chats" : "git"], ...(size.files > 0 ? [drawLines(size)] : []));
  const parts = [...(files.length > 0 ? [list] : []), ...drawNotes(notes)];
  above = [
    // In the conversation about a card, both would be about that.
    ...(folder && card === null ? [drawLook()] : []),
    ...(changes.last_task !== null && card === null ? [drawTask(changes.last_task, isBusy)] : []),
    ...(parts.length > 0 ? [el("section", "project-part", title, ...parts)] : []),
  ];
  return files;
}

/** What there is to say at the end about the whole project. */
function below({ together, board }: Update, own: FolderChange[]): Node[] {
  const isNothing = own.length === 0 && isUnchanged(together, board?.cards ?? []);
  return isNothing ? [nothing] : [];
}

function drawNotes(notes: string[]): HTMLElement[] {
  return notes.filter(Boolean).map((note) => el("p", "quiet", note));
}

/** Together the same as on the board. */
function drawTotal({ size }: CardWork): HTMLElement {
  return el("p", "total", el("span", "", text.changes.card.files(size.files)), drawLines(size));
}

function workNotes({ state, files, size }: CardWork, card: Card | undefined): string[] {
  const words = text.changes.card;
  const isDone = card?.column === "done";
  const base = card?.base ?? "";
  if (state === "looking") return [text.changes.loading];
  if (state === "failed") return [isDone ? words.gone(base) : words.failed];
  if (size.files === 0) return [isDone ? words.nothingMerged(base) : text.board.nothing];
  return [files.length < size.files ? text.changes.more(size.files - files.length) : "", isDone ? words.merged(base) : words.since(base)];
}

function tabNotes({ files, total, partial }: Update["changes"]): string[] {
  return [
    files.length < total ? text.changes.more(total - files.length) : "",
    partial ? text.changes.partial : "",
    total > 0 ? text.changes.help : text.changes.empty,
  ];
}

/** Whose bots have changed the file, as far as the app knows. */
function drawAuthors({ teams }: FolderChange): HTMLElement {
  if (teams.length === 0) {
    const nobody = el("span", "authors", text.whose.unknown);
    hint(nobody, text.whose.unknownHelp);
    return nobody;
  }
  const names = teams.map(({ team, sure }) => (sure ? teamName(team) : text.whose.perhaps(teamName(team))));
  const element = el("span", "authors", names.join(", "));
  if (teams.some(({ sure }) => !sure)) hint(element, text.whose.perhapsHelp);
  return element;
}

/** Leads to all the other files. */
function drawLook(): HTMLElement {
  const look = button("", "look-around", () => void lookAround());
  look.append(icon("read"), text.preview.look);
  return look;
}

function drawTask(task: string, isBusy: boolean): HTMLElement {
  const undo = button("", "undo", () => void askToUndo(null));
  undo.append(icon("undo"), text.undo.task);
  undo.disabled = isBusy;
  if (isBusy) hint(undo, text.undo.whenDone);
  const name = el("span", "", task);
  hint(name, task);
  return el("div", "last-task", undo, name);
}

function open(file: Row): Promise<void> {
  const { path, own, tab, load } = file;
  const isUpdate = opened?.path === path;
  opened = { path, own, tab };
  undoFile.hidden = !file.undo;
  const hasPicture = file.kind !== "removed" && (file.lines === "binary" || file.lines === "too_big" || (isVector(path) && file.lines !== "secret"));
  return show(file, load, isUpdate, hasPicture && own !== null ? { tab, path: own } : undefined);
}

/** What is different in a file that is not in the folder of the tab. */
export function showDiff(file: Change, load: () => Promise<Diff | null>): void {
  opened = undefined;
  undoFile.hidden = true;
  void show(file, load, false);
}

async function show(file: Change, load: () => Promise<Diff | null>, isUpdate: boolean, picture?: { tab: number; path: string }): Promise<void> {
  const id = ++request;
  heading.replaceChildren(icon(icons[file.kind]), el("span", "", file.path), describeLines(file));
  if (!isUpdate) content.replaceChildren(el("p", "quiet", text.changes.loading));
  if (!dialog.open) dialog.showModal();
  // What plays there goes on, even if something else has changed.
  if (isUpdate && isPreview && picture && !isVector(file.path)) return;
  if (isPreview) stopPreview();
  isPreview = picture !== undefined;
  content.classList.toggle("viewer", isPreview);
  if (picture) return drawPreview(content, picture.path, picture.tab, () => drawLinesOf(file, load));
  const nodes = await drawLinesOf(file, load);
  if (id !== request) return;
  content.replaceChildren(...nodes);
  if (!isUpdate) content.scrollTop = 0;
}
