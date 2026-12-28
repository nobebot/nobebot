import { avatar } from "../figure";
import { bots, currentTeam, nameOf, playerOf, teamName, tell } from "./cast";
import { revealCard } from "./changed-cards";
import { showDiff } from "./changes";
import { guard, leave, unsaved } from "./closing";
import { drawFiles } from "./diff";
import { button, el, find, fit } from "./dom";
import { hint } from "./hint";
import { icon, type IconName } from "./icons";
import { chosenPlayer, choosePlayer, forgetModels, takeModelField } from "./models";
import { row, toggle, tool } from "./rows";
import { Select } from "./select";
import { noticeText, text } from "./text";
import type { Board, BoardAction, Card, CardDraft, Change, Diff, Update } from "./view";
import { showView } from "./views";

/** Must match those in src-tauri/src/panel/board/mod.rs. */
export const MAX_TITLE = 100;
export const MAX_TEXT = 4000;
const MAX_FILES = 40;
/** The value for a bot of a team that the panel does not show. */
const SAME = "same";

/** How a state looks. Only what matters to the user has a color. */
export type Tone = "" | "busy" | "warn" | "good" | "bad";

const dialog = find("card-dialog", HTMLDialogElement);
let board: Board | null = null;
/** What the dialog shows, and about which card. Nothing for a new one. */
let page: "form" | "details" | "wish" | "removal" = "form";
let opened: Card | undefined;
let drawn = "";
/** What was in the form before the user has changed something. */
let before = "";
let wish: HTMLTextAreaElement | undefined;
/** The card has gone on without the user, so nobody can save this any more. */
let isLate = false;

const name = el("input");
name.id = "card-name";
name.maxLength = MAX_TITLE;
name.placeholder = text.board.form.titleExample;
const about = el("textarea");
about.id = "card-text";
about.rows = 4;
about.maxLength = MAX_TEXT;
about.placeholder = text.board.form.textExample;
about.addEventListener("input", () => fit(about));
const files = el("textarea");
files.id = "card-files";
files.rows = 1;
files.spellcheck = false;
files.placeholder = text.board.form.filesExample;
files.addEventListener("input", () => fit(files));
const filesHelp = el("p", "quiet", text.board.form.filesHelp);
filesHelp.id = "card-files-help";
files.setAttribute("aria-describedby", filesHelp.id);
const problem = el("p", "problem");
problem.id = "card-problem";
problem.setAttribute("role", "alert");
name.setAttribute("aria-describedby", problem.id);
name.addEventListener("input", () => (problem.textContent = ""));
const who = new Select("card-bot", () => showUsualPlayer());
const own = toggle("card-model", false, () => showModel());
const ownRow = row(own, text.board.form.model, text.board.form.modelHelp);
const modelPlace = el("div");

/** Asks the app to do something with the board of the folder. */
export function change(action: BoardAction): void {
  void tell("change_board", { action });
}

/** The user looks at another board, or something has happened on this one. */
export function followCards(update: Update): void {
  const isOther = board?.folder !== update.board?.folder;
  board = update.board;
  if (!dialog.open) return;
  if (isLate) return;
  if (isOther) return isWritten() ? keepText() : dialog.close();
  if (!opened) return;
  const card = board?.cards.find(({ id }) => id === opened!.id);
  if (!card) return isWritten() ? keepText() : dialog.close();
  const isMoved = card.column !== opened.column;
  if (isMoved && isWritten()) return keepText();
  opened = card;
  // The user may be writing, but not about something that has gone on without them.
  if (page === "details" ? card.column === "queue" : page === "wish" && isMoved) return dialog.close();
  if (page === "details" || (page === "form" && isMoved)) showDetails(card);
}

/** Whether something would get lost without the dialog. */
function isWritten(): boolean {
  if (page === "wish") return Boolean(wish?.value.trim());
  return page === "form" && readForm() !== before;
}

function readForm(): string {
  return JSON.stringify([name.value.trim(), about.value.trim(), readFiles(), who.value, own.checked]);
}

/** One in every line. */
function readFiles(): string[] {
  const lines = files.value.split("\n").map((line) => line.trim());
  return lines.filter(Boolean).slice(0, MAX_FILES);
}

/** The user can still copy it. */
function keepText(): void {
  isLate = true;
  dialog.querySelector<HTMLButtonElement>(".buttons .primary")!.disabled = true;
  const note = el("p", "problem", text.board.late);
  note.setAttribute("role", "alert");
  const sheet = dialog.querySelector(".sheet")!;
  sheet.append(note);
  note.scrollIntoView({ block: "nearest" });
}

guard(dialog, () => unsaved(isWritten()));

/** Everything about a card, or an empty form for a new one. */
export function openCard(card?: Card): void {
  drawn = "";
  changes = undefined;
  isOutputOpen = false;
  if (card && card.column !== "queue") showDetails(card);
  else showForm(card);
}

/** Why nothing goes on in this folder, if the user has closed it. */
export function closedBy(board: Board | null): "read_only" | "no_access" | undefined {
  const problem = board?.problem?.[0];
  return problem === "read_only" || problem === "no_access" ? problem : undefined;
}

/** How a card is doing, in a few words. */
export function describeCard(card: Card): [label: string, tone: Tone] {
  const { states, doing, tests, stops } = text.board;
  if (card.doing) return [doing[card.doing].replace("{base}", card.base ?? ""), "busy"];
  if (card.waiting) return [states.waiting, "warn"];
  if (card.working) return [card.solving ? states.solving : states.working, "busy"];
  // Whatever was wrong, now it is up to the next start.
  if (card.column === "queue") {
    const first = titleOf(card.after);
    return [first ? states.after(first) : card.branch ? states.sentBack : "", ""];
  }
  if (card.behind) return [states.behind, ""];
  // What was new in the user's branch is only news until the tests have run.
  const isOver = (card.stop?.why === "updated" || card.stop?.why === "changed") && card.tests !== "waiting";
  if (card.stop && !isOver) {
    const { why } = card.stop;
    return [stops[why], why === "stopped" ? "" : why === "failed" || why === "conflict" || why === "unsolved" || why === "git" ? "bad" : "warn"];
  }
  if (card.column !== "review") return ["", ""];
  const tone = { unknown: "", missing: "warn", waiting: "warn", passed: "good", failed: "bad", not_installed: "bad", too_slow: "bad" } as const;
  return [tests[card.tests], tone[card.tests]];
}

function titleOf(id: number | null): string {
  return board?.cards.find((card) => card.id === id)?.title ?? "";
}

/** Which bot works on it, and with what, if that is not its usual model. */
export function describeWorker(card: Card): string {
  const bot = card.bot === null ? text.talk.team : nameOf(card.worker);
  return card.player ? `${bot} · ${card.player.model ?? text.engines[card.player.engine]}` : bot;
}

function show(title: (Node | string)[], body: Node[], ...buttons: HTMLElement[]): void {
  const heading = el("h2", "", ...title);
  heading.id = "card-title";
  const sheet = el("div", "sheet", heading, ...body);
  isLate = false;
  dialog.replaceChildren(sheet, el("div", "buttons", ...buttons));
  if (!dialog.open) dialog.showModal();
}

/** A trash can in the corner, for what cannot be brought back. */
function trash(card: Card): HTMLElement {
  const remove = tool("trash", text.board.remove, () => askToRemove(card));
  remove.classList.add("end", "remove");
  remove.disabled = isBusy(card);
  if (remove.disabled) hint(remove, text.tabs.busy);
  return remove;
}

function isBusy({ working, doing }: Card): boolean {
  return working || doing !== null;
}

/* A new card, or one that waits in the queue. */

function showForm(card: Card | undefined): void {
  page = "form";
  opened = card;
  const { form } = text.board;
  name.value = card?.title ?? "";
  about.value = card?.text ?? "";
  files.value = card?.files.join("\n") ?? "";
  problem.textContent = "";
  const isElsewhere = card && card.bot !== null && card.team !== currentTeam();
  who.options = [
    { value: "", label: text.talk.team },
    ...(isElsewhere ? [{ value: SAME, label: `${nameOf(card.worker)} (${teamName(card.team)})` }] : []),
    ...bots().slice(1).map((bot) => ({ value: String(bot.id), label: nameOf(bot) })),
  ];
  who.value = isElsewhere ? SAME : String(card?.bot ?? "");
  own.checked = Boolean(card?.player);
  const save = button(card ? text.save : form.save, "primary", submit);
  show(
    [card ? form.edit : form.add],
    [
      labelled(form.title, name, name, problem),
      ...drawOrder(card),
      labelled(form.text, about),
      labelled(form.files, files, files, filesHelp),
      labelled(form.bot, who.button, who.element),
      ownRow,
      modelPlace,
      ...(card?.branch ? drawWork(card) : []),
    ],
    save,
    button(text.cancel, "", () => leave(dialog)),
    ...(card ? [trash(card)] : []),
  );
  before = readForm();
  showModel(card?.player ?? undefined);
  fit(about);
  fit(files);
  name.focus();
}

/** Why it does not start yet. */
function drawOrder(card: Card | undefined): Node[] {
  const first = titleOf(card?.after ?? null);
  return first ? [el("p", "quiet", text.board.why.after(first))] : [];
}

function labelled(label: string, input: HTMLElement, ...place: HTMLElement[]): HTMLElement {
  const element = el("label", "", label);
  element.htmlFor = input.id;
  return el("div", "field", element, ...(place.length > 0 ? place : [input]));
}

function showModel(player = chosenWorker()): void {
  modelPlace.replaceChildren(...(own.checked ? [takeModelField()] : []));
  if (own.checked) choosePlayer(player);
}

/** Another bot has another model to begin with. */
function showUsualPlayer(): void {
  if (own.checked) choosePlayer(chosenWorker());
}

function chosenWorker(): NonNullable<Card["player"]> {
  if (who.value === SAME && opened) return opened.worker;
  const bot = bots().find(({ id }) => String(id) === who.value) ?? bots()[0]!;
  // The tab may be about another card, which has nothing to do with this one.
  return opened && opened.worker.id === bot.id && !opened.player ? opened.worker : { ...playerOf(bot), ...pick(bot) };
}

function pick({ engine, model, effort }: NonNullable<Card["player"]>): NonNullable<Card["player"]> {
  return { engine, model, effort };
}

function submit(): void {
  if (isLate) return;
  if (!name.value.trim()) {
    problem.textContent = text.board.form.titleMissing;
    name.focus();
    return;
  }
  const bot = who.value === SAME ? opened!.bot : who.value ? Number(who.value) : null;
  const draft: CardDraft = {
    title: name.value.trim(),
    text: about.value.trim(),
    files: readFiles(),
    bot,
    player: own.checked ? pick(chosenPlayer()) : null,
  };
  change(opened ? { do: "change", card: opened.id, draft } : { do: "add", cards: [draft] });
  dialog.close();
}

name.addEventListener("keydown", (event) => {
  if (event.key !== "Enter" || event.isComposing) return;
  event.preventDefault();
  submit();
});
dialog.addEventListener("keydown", (event) => {
  if (page !== "form" || event.key !== "Enter" || !(event.ctrlKey || event.metaKey)) return;
  event.preventDefault();
  submit();
});
dialog.addEventListener("close", () => {
  if (page === "form") forgetModels();
  opened = undefined;
  request += 1;
});

/* A card that somebody works on, or has worked on. */

/** The files that the opened card has changed, and for which state of it. */
let changes: { card: number; state: string; files: Change[] | null } | undefined;
/** Answers to older questions do not count any more. */
let request = 0;
let isOutputOpen = false;

function showDetails(card: Card): void {
  const closed = closedBy(board);
  const now = JSON.stringify([card, closed]);
  if (page === "details" && dialog.open && now === drawn) return;
  const wasOpen = dialog.open && page === "details" && opened?.id === card.id;
  const focused = document.activeElement;
  const kept = wasOpen && focused instanceof HTMLElement && dialog.contains(focused) ? labelOf(focused) : "";
  const top = wasOpen ? dialog.querySelector(".sheet")!.scrollTop : 0;
  page = "details";
  opened = card;
  drawn = now;
  const worker = el("p", "about-card", avatar(card.worker), el("span", "", describeWorker(card)));
  if (card.branch) worker.append(icon("branch"), el("code", "", card.branch), el("span", "", `→ ${card.base}`));
  const body: Node[] = [worker];
  if (card.text) body.push(el("p", "card-text", card.text));
  body.push(...drawState(card), ...drawTests(card), ...drawWork(card));
  const accepting = card.acceptable ? text.board.acceptHelp(card.branch!, card.base!) : "";
  const note = closed && card.column !== "done" ? text.board.problems[closed] : accepting;
  if (note) body.push(el("p", "quiet", note));
  show([card.title], body, ...drawButtons(card));
  dialog.querySelector(".sheet")!.scrollTop = top;
  const buttons = [...dialog.querySelectorAll<HTMLElement>("button, summary")];
  (buttons.find((other) => kept && labelOf(other) === kept) ?? dialog.querySelector<HTMLElement>(".buttons button"))?.focus();
}

function labelOf(element: HTMLElement): string {
  return element.ariaLabel ?? element.textContent ?? "";
}

function drawButtons(card: Card): HTMLElement[] {
  const { id, column, stop } = card;
  // Nothing of it would happen in a closed folder.
  const busy = isBusy(card);
  const isOpen = !closedBy(board);
  const act = (label: string, action: BoardAction, className = "") => button(label, className, () => change(action));
  const buttons: HTMLElement[] = [];
  const { board: words } = text;
  // Accepting would only find the same conflict, and nobody has to reject the card for it.
  const isStuck = stop?.why === "conflict" || stop?.why === "unsolved";
  if (card.working || card.doing === "testing") buttons.push(act(text.stop, { do: "stop", card: id }));
  if (card.tab !== null) {
    const isAsked = card.waiting || stop?.why === "question";
    const talk = button(isAsked ? words.answer : words.talk, isAsked ? "primary" : "", () => openTalk(card));
    if (isAsked) buttons.unshift(talk);
    else buttons.push(talk);
  }
  if (card.branch) buttons.push(button(text.side.changes, "", () => openChanges(card)));
  if (isOpen && !busy && column === "progress" && stop && stop.why !== "question" && !isStuck) {
    buttons.unshift(act(words.continue, { do: "continue", card: id }, "primary"));
  }
  if (isOpen && !busy && column === "review") {
    const isTested = card.tests !== "waiting";
    const hasTests = card.commands.length > 0;
    if (hasTests && card.tests !== "passed") {
      buttons.unshift(act(isTested ? words.testAgain : words.test, { do: "test", card: id }, isStuck ? "" : "primary"));
    }
    if (card.acceptable) buttons.unshift(act(words.accept, { do: "accept", card: id }, isStuck ? "" : "primary"));
  }
  if (isOpen && !busy && isStuck) {
    const label = stop.why === "conflict" ? words.solve : words.tryAgain;
    buttons.unshift(act(label, { do: "solve", card: id }, "primary"));
  }
  if (!busy && (column === "review" || (column === "progress" && stop))) {
    buttons.push(button(words.reject, "", () => askForWish(card)));
  }
  // Whoever works on it goes on.
  return [...buttons, button(text.changes.close, "", () => dialog.close()), trash(card)];
}

function openTalk({ tab }: Card): void {
  dialog.close();
  void tell("select_tab", { tab });
  showView("chat");
}

function openChanges({ id }: Card): void {
  dialog.close();
  showView("changes");
  revealCard(id);
}

/** Why nobody goes on with it, and what the user can do. */
function drawState(card: Card): Node[] {
  const { why } = text.board;
  const { stop, base } = card;
  const [label, tone] = describeCard(card);
  const more: Node[] = [];
  const say = (words: string) => more.push(el("p", "", words));
  if (card.waiting) say(why.waiting);
  else if (stop && !isBusy(card)) {
    if (stop.why === "failed") {
      say(noticeText(stop.notice, stop.engine));
      if (stop.detail) more.push(el("p", "detail", stop.detail));
    } else if (stop.why === "git") {
      say(text.board.problems[stop.problem].replaceAll("{base}", base ?? ""));
      if (stop.detail) more.push(el("pre", "", stop.detail));
    } else {
      const reason = stop.why === "unsolved" && stop.files.length === 0 ? "untested" : stop.why;
      say(why[reason].replaceAll("{base}", base ?? ""));
      if (stop.why === "conflict" || stop.why === "unsolved") more.push(el("ul", "", ...stop.files.map((file) => el("li", "", el("code", "", file)))));
    }
  }
  if (card.solving && isBusy(card)) say(why.solving.replaceAll("{base}", base ?? ""));
  // The tests have a place of their own.
  if (more.length === 0 && ((card.column === "review" && !card.behind) || !label) && !card.doing) return [];
  return [el("div", `state-box ${tone}`, el("b", "", icon(markOf(tone)), label), ...more)];
}

function markOf(tone: Tone): IconName {
  return ({ "": "info", busy: "again", warn: "warning", good: "done", bad: "warning" } as const)[tone];
}

function drawTests(card: Card): Node[] {
  if (!["review", "done"].includes(card.column) || card.tests === "unknown") return [];
  const { tests, testsWhy, output } = text.board;
  const tone = card.tests === "passed" ? "good" : ["missing", "waiting"].includes(card.tests) ? "warn" : "bad";
  const why = testsWhy[card.tests];
  const result = el("p", `result ${tone}`, icon(markOf(tone)), el("span", "", tests[card.tests]));
  const parts: Node[] = [el("h3", "", text.board.testsTitle), result];
  if (why) parts.push(el("p", "", why));
  if (card.commands.length > 0) {
    parts.push(el("p", "commands-of", ...card.commands.map((command) => el("code", "", command))));
  }
  if (["passed", "failed", "too_slow"].includes(card.tests)) {
    const printed = el("pre", "", text.changes.loading);
    const box = el("details", "output", el("summary", "", icon("right"), output), printed);
    const load = () => {
      isOutputOpen = box.open;
      if (!box.open) return;
      void tell<string>("card_output", { card: card.id }).then((words) => {
        printed.textContent = words || text.board.noOutput;
        // How it went is at the end.
        printed.scrollTop = printed.scrollHeight;
      });
    };
    box.addEventListener("toggle", load);
    box.open = isOutputOpen;
    parts.push(box);
  }
  return parts;
}

/** What is on the branch of the card. */
function drawWork(card: Card): Node[] {
  if (!card.branch) return [];
  const place = el("div", "files-of");
  const state = JSON.stringify([card.version, card.column]);
  const draw = () => {
    if (!place.isConnected && changes?.state !== state) return;
    const files = changes?.card === card.id ? changes.files : undefined;
    const note = files === undefined ? text.changes.loading : files === null ? text.board.noChanges : files.length === 0 ? text.board.nothing : "";
    const load = (file: Change) => showDiff(file, () => tell<Diff | null>("card_diff", { card: card.id, path: file.path }));
    place.replaceChildren(...(note ? [el("p", "quiet", note)] : [drawFiles(files!, load)]));
  };
  draw();
  if (changes?.card !== card.id || changes.state !== state) {
    const id = ++request;
    void tell<Change[] | null>("card_changes", { card: card.id }).then((files) => {
      if (id !== request) return;
      changes = { card: card.id, state, files };
      draw();
    });
  }
  const parts: Node[] = [el("h3", "", text.side.changes), place];
  if (card.left_out.length > 0) parts.push(el("p", "quiet", text.board.leftOut(card.left_out.join(", "))));
  return parts;
}

/* Questions before something happens to the work of the bots. */

function askForWish(card: Card): void {
  page = "wish";
  const words = text.board.wish;
  const field = (wish = el("textarea"));
  field.id = "card-wish";
  field.rows = 3;
  field.maxLength = MAX_TEXT / 2;
  field.placeholder = words.example;
  field.addEventListener("input", () => fit(field));
  const { stop } = card;
  const help = stop?.why === "conflict" || stop?.why === "unsolved" ? words.conflictHelp : words.help;
  const send = button(words.send, "primary", () => {
    change({ do: "reject", card: card.id, wish: field.value.trim() });
    dialog.close();
  });
  const back = button(text.cancel, "", () => showDetails(opened ?? card));
  show([icon("undo"), words.title(card.title)], [el("p", "", help), labelled(words.label, field)], send, back);
  field.focus();
}

function askToRemove(card: Card): void {
  page = "removal";
  const { removal } = text.board;
  const branch = toggle("card-branch", false, () => {});
  const body: Node[] = [];
  if (card.branch) {
    body.push(el("p", "", removal.help(card.branch)), row(branch, removal.branch(card.branch), removal.branchHelp));
  } else {
    body.push(el("p", "", removal.plain));
  }
  const stay = button(text.cancel, "primary", () => openCard(opened ?? card));
  const agree = button(text.board.remove, "danger", () => {
    change({ do: "remove", card: card.id, with_branch: branch.checked });
    dialog.close();
  });
  show([icon("warning"), removal.title(card.title)], body, stay, agree);
  stay.focus();
}
