import { tell } from "./cast";
import { describeCard } from "./card";
import { drawLines } from "./diff";
import { button, el, settle } from "./dom";
import { FileFolds } from "./file-folds";
import { hint } from "./hint";
import { icon } from "./icons";
import { sortCards } from "./project-changes";
import { text } from "./text";
import type { Card, Change, Diff, Update } from "./view";
import { isOnlyTeam } from "./whose";

/** A card. It stays the same element, so that nothing jumps while a bot goes on. */
interface Fold {
  card: Card;
  element: HTMLLIElement;
  head: HTMLButtonElement;
  body: HTMLElement;
  note: HTMLElement;
  files: FileFolds;
  isOpen: boolean;
  drawn: string;
  /** The version of the changes that is shown. */
  loaded: string;
}

const folds = new Map<number, Fold>();
const followers: (() => void)[] = [];
/** The card that the user has come for. */
let wanted: number | null = null;

const open = part(text.changes.project.open);
const done = part(text.changes.project.done);
const others = el("p", "quiet");
const older = el("p", "quiet");

function part(title: string): { element: HTMLElement; list: HTMLElement } {
  const list = el("ul", "folds");
  return { element: el("section", "project-part", el("h3", "", title), list), list };
}

/** Calls it when a card has to be there that is usually too old. */
export function onReveal(act: () => void): void {
  followers.push(act);
}

/** Opens a card and shows it. */
export function revealCard(id: number): void {
  wanted = id;
  for (const act of followers) act();
  const fold = folds.get(id);
  if (!fold) return;
  setOpen(fold, true);
  fold.element.scrollIntoView({ block: "start" });
  fold.head.focus({ preventScroll: true });
}

/** The user looks at another folder, where the numbers belong to other cards. */
export function forgetCards(): void {
  folds.clear();
  wanted = null;
}

/** The cards that somebody works on or that wait for the user, and then what is done. */
export function drawCards(update: Update): Node[] {
  const sorted = sortCards(update.board?.cards ?? [], isOnlyTeam() ? update.team : null, wanted);
  const shown = [...sorted.open, ...sorted.done];
  for (const id of folds.keys()) if (!shown.some((card) => card.id === id)) folds.delete(id);
  settle(open.list, sorted.open.map(draw));
  settle(done.list, sorted.done.map(draw));
  others.textContent = text.changes.project.otherCards(sorted.others);
  older.textContent = text.changes.project.older(sorted.older);
  return [
    ...(sorted.open.length > 0 ? [open.element] : []),
    ...(sorted.done.length > 0 ? [done.element] : []),
    ...(sorted.older > 0 ? [older] : []),
    ...(sorted.others > 0 ? [others] : []),
  ];
}

function draw(card: Card): HTMLElement {
  const fold = folds.get(card.id) ?? create(card);
  fold.card = card;
  const [state, tone] = describeCard(card);
  const column = text.board.columns[card.column];
  const { files, added, removed } = card.size;
  const now = JSON.stringify([card.title, column, state, tone, card.size]);
  if (now !== fold.drawn) {
    fold.drawn = now;
    const label = el("span", "path", el("b", "", card.title), el("span", `mood ${tone}`, state ? `${column} · ${state}` : column));
    // As on the board, which says nothing about files without lines.
    const count = added + removed > 0 ? drawLines(card.size) : el("span", "lines", files > 0 ? text.changes.card.files(files) : text.changes.project.unchanged);
    fold.head.replaceChildren(icon("right"), label, count);
    hint(fold.head, card.title.length > 60 ? card.title : "");
  }
  if (fold.isOpen) void load(fold);
  return fold.element;
}

function create(card: Card): Fold {
  const head = button("", "fold", () => setOpen(fold, !fold.isOpen));
  const note = el("p", "quiet");
  const files = new FileFolds((path) => tell<Diff | null>("card_diff", { card: card.id, path }));
  const body = el("div", "fold-body", note, files.element);
  body.id = `changes-of-${card.id}`;
  body.hidden = true;
  head.setAttribute("aria-expanded", "false");
  head.setAttribute("aria-controls", body.id);
  const element = el("li", "", head, body);
  const fold: Fold = { card, element, head, body, note, files, isOpen: false, drawn: "", loaded: "" };
  folds.set(card.id, fold);
  return fold;
}

function setOpen(fold: Fold, isOpen: boolean): void {
  fold.isOpen = isOpen;
  fold.body.hidden = !isOpen;
  fold.head.setAttribute("aria-expanded", String(isOpen));
  if (isOpen) void load(fold);
}

/** Gets the files again whenever the card has changed something. */
async function load(fold: Fold): Promise<void> {
  const { id, version, column } = fold.card;
  const newest = JSON.stringify([version, column]);
  if (fold.loaded === newest) return;
  if (!fold.loaded) say(fold, text.changes.loading);
  fold.loaded = newest;
  const files = await tell<Change[] | null>("card_changes", { card: id }).catch(() => null);
  // Something newer may be on its way.
  if (folds.get(id) !== fold || fold.loaded !== newest) return;
  showFiles(fold, files);
}

function say({ note }: Fold, words: string): void {
  note.textContent = words;
  note.hidden = !words;
}

function showFiles(fold: Fold, files: Change[] | null): void {
  const { column, base } = fold.card;
  const words = text.changes.card;
  const isDone = column === "done";
  const missing = fold.files.show(files ?? []);
  const nothing = isDone ? words.nothingMerged(base ?? "") : text.board.nothing;
  say(fold, files === null ? (isDone ? words.gone(base ?? "") : words.failed) : files.length === 0 ? nothing : missing > 0 ? text.changes.more(missing) : "");
}
