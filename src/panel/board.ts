import { avatar } from "../figure";
import { change, closedBy, describeCard, describeWorker, followCards, openCard } from "./card";
import { drawLines } from "./diff";
import { button, el, find } from "./dom";
import { hint } from "./hint";
import { icon } from "./icons";
import { chooseFolder } from "./known-folders";
import { openPlan } from "./plan";
import { toggle, tool } from "./rows";
import { showSettings } from "./settings";
import { teamName } from "./teams";
import { text } from "./text";
import type { Board, Card, Column, Update } from "./view";
import { currentView, markView, onView, showView } from "./views";
import { hasOtherTeams, isOnlyTeam, onWhose } from "./whose";

const COLUMNS: Column[] = ["queue", "progress", "review", "done"];
/** How far the mouse moves before it is more than a click. */
const SLACK = 5;
/** Near the edge of the queue, it scrolls. */
const EDGE = 28;

const page = find("board", HTMLElement);
const columns = COLUMNS.map((name) => {
  const count = el("span", "count");
  const list = el("ol");
  const title = el("h3", "", text.board.columns[name], count);
  title.id = `column-${name}`;
  list.setAttribute("aria-labelledby", title.id);
  const nothing = el("p", "quiet", text.board.empty[name]);
  return { name, count, list, nothing, element: el("section", "column", title, list, nothing) };
});
const queue = columns[0]!.list;
const all = el("div", "columns", ...columns.map(({ element }) => element));

const add = iconButton("plus", text.board.form.add, () => openCard());
const plan = iconButton("plan", text.board.plan.open, openPlan);
hint(plan, text.board.plan.openHelp);
const start = iconButton("start", text.board.start, () => change({ do: "start" }));
start.classList.add("primary");
const auto = toggle("board-auto", false, (on) => change({ do: "set_auto", on }));
const autoLabel = el("label", "", text.board.auto);
autoLabel.htmlFor = auto.id;
const autoBox = el("div", "auto", autoLabel, auto);
hint(autoBox, text.board.autoHelp);
auto.setAttribute("aria-description", text.board.autoHelp);
/** Why the next card does not start by itself. */
const autoNews = button("", "link", () => reach(autoNewsCard));
let autoNewsCard: number | null = null;
/** What has to be decided first, and what has happened while the user was away. */
const notes = el("div", "notes");
/** The user only sees the cards of one team. */
const others = el("p", "quiet others");
/** For screen readers, when a card has a new place. */
const spoken = el("p", "hidden");
spoken.setAttribute("role", "status");

/** A card in its column. It stays the same element, so that the keyboard and the mouse keep it. */
interface Ticket {
  id: number;
  element: HTMLLIElement;
  open: HTMLButtonElement;
  drawn: string;
}
const tickets = new Map<number, Ticket>();
let board: Board | null = null;
let view: Update | undefined;
let drawnNotes = "";
/** What the user drags at the moment. */
let dragging: { stop: () => void } | undefined;
/** The mouse button goes up after dragging, which is not a click. */
let wasDragged = false;

export function setUpBoard(): void {
  page.append(el("div", "board-bar", add, plan, el("span", "space"), autoNews, autoBox, start), notes, others, all, spoken);
  all.addEventListener("keydown", move);
  onView(look);
  onWhose(() => view && showBoard(view));
  window.addEventListener("focus", look);
  look();
}

function iconButton(name: "plus" | "plan" | "start", label: string, act: () => void): HTMLButtonElement {
  const element = button("", "", act);
  element.append(icon(name), el("span", "", label));
  return element;
}

/** Git may have changed since the last time. */
function look(): void {
  if (currentView() === "board" && view?.board) change({ do: "look" });
}

export function showBoard(update: Update): void {
  const isOther = update.board?.folder !== board?.folder;
  view = update;
  board = update.board;
  if (isOther) {
    dragging?.stop();
    look();
  }
  followCards(update);
  showNeed();
  showBar();
  showNotes();
  if (!dragging) showCards();
}

/** A dot in the left panel, when the user can do something. */
function showNeed(): void {
  const cards = board?.cards ?? [];
  const isNeeded = cards.some((card) => card.waiting || ["question", "unsolved"].includes(card.stop?.why ?? "") || card.tests === "waiting");
  const news = isNeeded ? text.tabs.states.waiting : board?.news.length ? text.board.news : "";
  markView("board", 0, news, isNeeded);
}

function showBar(): void {
  const first = board?.cards.find(({ column, doing, after }) => column === "queue" && !doing && after === null);
  const blocked = board?.cards.find(({ column }) => column === "queue");
  const isCard = view!.card !== null;
  const obstacle = !board
    ? text.folderFirst
    : board.problem
      ? text.board.problemFirst
      : !isCard && !view!.folder?.ready
        ? text.decideFirst
        : "";
  add.disabled = plan.disabled = !board;
  start.disabled = !first || obstacle !== "";
  hint(start, obstacle || (first ? text.board.startHelp(first.title) : blocked ? text.board.allWait : text.board.nothingToStart));
  auto.disabled = obstacle !== "" && !board?.auto;
  auto.checked = Boolean(board?.auto);
  const known = (id: number | null | undefined) => board?.cards.find((card) => card.id === id);
  const waits = board?.auto ? known(board.waits_for) : undefined;
  const ended = known(board?.stopped_by);
  // As long as somebody just works, there is nothing to say.
  const isReady = waits?.column === "review" && !waits.doing && !waits.behind;
  const needed = waits && (waits.waiting || waits.stop || isReady) ? waits : undefined;
  const news = needed ? text.board.autoWaits(needed.title) : ended ? text.board.autoStopped(ended.title) : "";
  autoNews.hidden = !news;
  autoNewsCard = (needed ?? ended)?.id ?? null;
  if (autoNews.textContent !== news) autoNews.textContent = news;
}

function showNotes(): void {
  const cards = board?.news.flatMap((id) => board!.cards.find((card) => card.id === id) ?? []) ?? [];
  // Whoever has closed the folder has decided.
  const isClosed = Boolean(closedBy(board));
  const isReady = view!.card !== null || !view!.folder || view!.folder.ready || isClosed;
  const now = JSON.stringify([board?.folder, board?.problem, cards, isReady]);
  if (now === drawnNotes) return;
  drawnNotes = now;
  const drawn: HTMLElement[] = [];
  if (!board) {
    const choose = button(text.chooseFolder, "primary", () => void chooseFolder());
    drawn.push(note("folder", text.folderFirst, text.board.folderHelp, choose));
  } else if (!isReady) {
    drawn.push(note("warning", text.decideFirst, text.board.decideHelp, button(text.board.toChat, "primary", () => showView("chat"))));
  } else if (board.problem) {
    drawn.push(drawProblem(board.problem));
  }
  if (cards.length > 0) drawn.push(drawNews(cards));
  notes.replaceChildren(...drawn);
}

function note(name: "folder" | "warning" | "branch" | "info", title: string, about: string, ...end: HTMLElement[]): HTMLElement {
  const words = el("div", "", el("b", "", title), el("p", "", about));
  return el("div", "note-box", icon(name), words, ...end);
}

function drawProblem([problem, detail]: NonNullable<Board["problem"]>): HTMLElement {
  const { git, problems, problemTitle } = text.board;
  if (problem === "no_git" || problem === "no_commit") {
    // Only once.
    const agree = button(git.agree[problem], "primary", () => {
      agree.disabled = true;
      change({ do: "set_up_git" });
    });
    return note("branch", git.title[problem], git.help[problem], agree);
  }
  const isClosed = Boolean(closedBy(board));
  const end = isClosed ? [button(text.access.change, "primary", () => showSettings("work"))] : [];
  const element = note("warning", problemTitle, problems[problem].replaceAll("{base}", ""), ...end);
  if (detail) element.children[1]!.append(el("pre", "", detail));
  return element;
}

/** What has happened while the user was away, card by card. */
function drawNews(cards: Card[]): HTMLElement {
  const rows = cards.map((card) => {
    const [state, tone] = describeCard(card);
    const label = state || text.board.columns[card.column];
    const row = button("", "news-row", () => openCard(board!.cards.find(({ id }) => id === card.id)));
    row.append(el("span", "", card.title), el("span", `mood ${tone}`, label));
    return el("li", "", row);
  });
  const close = tool("close", text.board.dismiss, () => change({ do: "dismiss" }));
  const element = note("info", text.board.away, text.board.awayCount(cards.length), close);
  element.children[1]!.append(el("ul", "", ...rows));
  return element;
}

function showCards(): void {
  const known = board?.cards ?? [];
  const cards = isOnlyTeam() ? known.filter(({ team }) => team === view!.team) : known;
  const away = known.length - cards.length;
  others.hidden = away === 0;
  others.textContent = away > 0 ? text.whose.otherCards(away) : "";
  const focused = document.activeElement;
  for (const [id, { element }] of tickets) {
    if (cards.some((card) => card.id === id)) continue;
    element.remove();
    tickets.delete(id);
  }
  for (const { name, count, list, nothing } of columns) {
    const own = cards.filter(({ column }) => column === name);
    // What is new is above, because the end is far away after some time.
    if (name === "done") own.reverse();
    const elements = own.map((card) => draw(card));
    if (elements.some((element, index) => list.children[index] !== element) || list.children.length !== elements.length) {
      list.replaceChildren(...elements);
    }
    count.textContent = own.length > 0 ? String(own.length) : "";
    nothing.hidden = own.length > 0;
  }
  all.hidden = !board;
  if (focused instanceof HTMLElement && focused.isConnected && focused !== document.activeElement && all.contains(focused)) focused.focus();
}

function draw(card: Card): HTMLElement {
  const ticket = tickets.get(card.id) ?? create(card.id);
  const { element, open } = ticket;
  const team = hasOtherTeams() && !isOnlyTeam() ? teamName(card.team) : "";
  const [state, tone] = describeCard(card);
  const now = JSON.stringify([card, team, state]);
  if (now === ticket.drawn) return element;
  ticket.drawn = now;
  const { added, removed } = card.size;
  const foot = el("span", "foot", avatar(card.worker), el("span", "who", team ? `${team} · ${describeWorker(card)}` : describeWorker(card)));
  if (added + removed > 0) {
    foot.append(drawLines({ added, removed }));
  }
  open.replaceChildren(el("b", "", card.title), ...(state ? [el("span", `mood ${tone}`, state)] : []), foot);
  hint(open, card.title.length > 60 ? card.title : "");
  const isQueued = card.column === "queue";
  element.classList.toggle("queued", isQueued);
  if (isQueued) open.setAttribute("aria-keyshortcuts", "Alt+ArrowUp Alt+ArrowDown");
  else open.removeAttribute("aria-keyshortcuts");
  return element;
}

function create(id: number): Ticket {
  const open = button("", "ticket", () => {
    if (!wasDragged) openCard(board?.cards.find((card) => card.id === id));
    wasDragged = false;
  });
  const ticket: Ticket = { id, element: el("li", "", open), open, drawn: "" };
  open.addEventListener("pointerdown", (event) => {
    wasDragged = false;
    if (event.button === 0 && event.pointerType !== "touch" && ticket.element.classList.contains("queued")) drag(ticket, event);
  });
  tickets.set(id, ticket);
  return ticket;
}

/** Where the user finds a card again. */
function reach(id: number | null): void {
  const card = board?.cards.find((card) => card.id === id);
  if (card) openCard(card);
}

/** Those in the queue, as they are drawn. */
function queued(): Ticket[] {
  return [...queue.children].flatMap((element) => [...tickets.values()].find((ticket) => ticket.element === element) ?? []);
}

/** Tells the app the new place. The panel shows it already. */
function put(ticket: Ticket): void {
  const others = queued();
  const at = others.indexOf(ticket);
  change({ do: "move", card: ticket.id, before: others[at + 1]?.id ?? null });
  spoken.textContent = text.board.place(at + 1, others.length);
}

/** With the arrow keys from card to card, and together with Alt to another place in the queue. */
function move(event: KeyboardEvent): void {
  if (event.ctrlKey || event.metaKey || event.shiftKey) return;
  const column = columns.find(({ list }) => list.contains(document.activeElement));
  if (!column) return;
  const elements = [...column.list.children] as HTMLElement[];
  const element = elements.find((it) => it.contains(document.activeElement))!;
  const at = elements.indexOf(element);
  const up = { ArrowUp: -1, ArrowDown: 1 }[event.key];
  const side = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
  if (event.altKey) {
    if (!up || column.list !== queue || dragging) return;
    event.preventDefault();
    const other = elements[at + up];
    const ticket = [...tickets.values()].find((it) => it.element === element);
    if (!other || !ticket) return;
    if (up < 0) other.before(element);
    else other.after(element);
    ticket.open.focus();
    element.scrollIntoView({ block: "nearest" });
    return put(ticket);
  }
  if (up) focusOn(elements[at + up]);
  else if (side) {
    // The next column with something in it.
    let index = columns.indexOf(column) + side;
    while (columns[index]?.list.children.length === 0) index += side;
    const next = columns[index]?.list.children;
    focusOn(next?.[Math.min(at, next.length - 1)]);
  } else return;
  event.preventDefault();
}

function focusOn(element: Element | undefined): void {
  const open = element?.querySelector<HTMLElement>(".ticket");
  open?.focus();
  open?.scrollIntoView({ block: "nearest", inline: "nearest" });
}

/** The card follows the mouse, and the others make room for it. */
function drag(ticket: Ticket, { clientX, clientY }: PointerEvent): void {
  const { element } = ticket;
  const grabbed = clientY - element.getBoundingClientRect().top;
  const before = element.nextElementSibling;
  const listeners = new AbortController();
  const { signal } = listeners;
  let isMoving = false;
  const stop = () => {
    listeners.abort();
    dragging = undefined;
    element.classList.remove("dragged");
    element.style.translate = "";
    page.classList.remove("dragging");
  };
  const give = () => {
    stop();
    queue.insertBefore(element, before?.parentElement === queue ? before : null);
    showCards();
  };
  const follow = (event: PointerEvent) => {
    if (!isMoving) {
      if (Math.hypot(event.clientX - clientX, event.clientY - clientY) < SLACK) return;
      isMoving = true;
      wasDragged = true;
      dragging = { stop: give };
      element.classList.add("dragged");
      page.classList.add("dragging");
    }
    const { top, bottom } = queue.getBoundingClientRect();
    if (event.clientY < top + EDGE) queue.scrollTop -= 10;
    else if (event.clientY > bottom - EDGE) queue.scrollTop += 10;
    const wanted = event.clientY - grabbed - top + queue.scrollTop;
    const middle = wanted + element.offsetHeight / 2;
    const others = [...queue.children].filter((other) => other !== element) as HTMLElement[];
    const next = others.find((other) => other.offsetTop + other.offsetHeight / 2 > middle) ?? null;
    if (next !== element.nextElementSibling) queue.insertBefore(element, next);
    const end = queue.lastElementChild as HTMLElement;
    const last = end.offsetTop + end.offsetHeight - element.offsetHeight;
    element.style.translate = `0 ${Math.max(0, Math.min(wanted, last)) - element.offsetTop}px`;
  };
  const leave = () => {
    if (!isMoving) return stop();
    stop();
    ticket.open.focus();
    if (element.nextElementSibling !== before) put(ticket);
    showCards();
  };
  window.addEventListener("pointermove", follow, { signal });
  window.addEventListener("pointerup", leave, { signal });
  window.addEventListener("pointercancel", give, { signal });
  window.addEventListener("blur", () => isMoving && give(), { signal });
  window.addEventListener(
    "keydown",
    (event) => {
      if (event.key !== "Escape" || !isMoving) return;
      event.preventDefault();
      event.stopPropagation();
      give();
    },
    { capture: true, signal },
  );
}
