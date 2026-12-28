import { avatar } from "../figure";
import { isAnybodyBusy, nameOf, tell } from "./cast";
import { describeCard } from "./card";
import { CommitList, type Entry } from "./commit-list";
import { drawLines } from "./diff";
import { button, el, find } from "./dom";
import { FileFolds } from "./file-folds";
import { hint } from "./hint";
import { icon } from "./icons";
import { Select } from "./select";
import { text } from "./text";
import type { Card, Commit, Diff, GitProblem, History, HistoryFilter, Moment, MomentChanges, TracedCard, Update } from "./view";
import { fullTime, shortTime } from "./when";

/** So many commits come first, and then always twice as many. */
const FIRST = 500;
/** How often to look for new commits while a bot works. In milliseconds. */
const PAUSE = 3000;
/** At one commit. */
const MOST_REFS = 2;

/** What an open commit shows. */
interface Opened {
  files: FileFolds;
  about: HTMLElement;
  note: HTMLElement;
  /** What was loaded. A commit never changes, but what is not in one does. */
  loaded: string;
}

let view: Update | undefined;
let folder: string | undefined;
let history: History | undefined;
let problem: GitProblem | undefined;
let filter: HistoryFilter = "all";
let count = FIRST;
/** What the app has already been asked for. */
let asked = "";
let isLoading = false;
/** Something has happened since the last question. */
let isOutdated = false;
let isShown = false;
let timer: number | undefined;
const opened = new WeakMap<HTMLElement, Opened>();

const choice = new Select("commit-filter", (value) => {
  filter = value.startsWith("card-") ? { card: Number(value.slice(5)) } : (value as "all" | "main");
  count = FIRST;
  history = undefined;
  void load();
  draw();
  page.scrollTop = 0;
});
choice.button.setAttribute("aria-label", text.commits.filter);
/** Which commits there are, for the bar at the top. */
export const filterBox = choice.element;
const page = find("page-changes", HTMLElement);
const state = el("p", "repo");
const note = el("p", "quiet");
const more = el("p", "quiet", text.commits.more);
const list = new CommitList(page, text.commits.list, () => {
  if (!history?.has_more || history.commits.length < count) return;
  count *= 2;
  void load();
});
const parts = [state, note, list.element, more];
let toCards = () => {};

/** `act` leads to the files that are not in a commit. */
export function setUpCommits(act: () => void): void {
  toCards = act;
}

/** The user looks at something else. */
export function hideCommits(): void {
  isShown = false;
  window.clearInterval(timer);
  timer = undefined;
}

/** Everything about the history of the project. */
export function drawCommits(update: Update): Node[] {
  const isNew = !isShown;
  isShown = true;
  view = update;
  timer ??= window.setInterval(() => {
    if (isAnybodyBusy() || view?.board?.cards.some(({ doing }) => doing)) void load();
  }, PAUSE);
  const place = update.card === null ? update.folder?.path : update.board?.folder;
  if (place !== folder) {
    folder = place;
    [filter, count, history, problem] = ["all", FIRST, undefined, undefined];
  }
  const cards = update.board?.cards ?? [];
  if (typeof filter === "object" && !cards.some(({ id, branch }) => id === (filter as { card: number }).card && branch !== null)) filter = "all";
  // A bot can say a lot without any change to the project.
  const about = cards.map(({ id, title, column, version, branch, doing, working }) => [id, title, column, version, branch, doing, working]);
  const now = JSON.stringify([folder, filter, about, update.together.size, update.phase === "ready", update.folder?.ready, update.folder?.access]);
  if (isNew || now !== asked) {
    asked = now;
    void load();
  }
  draw();
  return parts;
}

/** Gets the commits, unless they are the same as before. */
export async function load(): Promise<void> {
  if (!isShown || document.hidden || folder === undefined) return;
  isOutdated = isLoading;
  if (isLoading) return;
  isLoading = true;
  const of = [folder, JSON.stringify(filter), count];
  try {
    const found = await tell<History | null>("history", { filter, count, version: history?.version ?? null });
    const isSame = of.every((value, index) => value === [folder, JSON.stringify(filter), count][index]);
    if (!isSame) isOutdated = true;
    else {
      if (found) history = found;
      problem = undefined;
    }
  } catch (error) {
    // What the user sees stays there if git only had a bad moment.
    const why = error as GitProblem;
    if (!history || why === "no_git" || why === "no_access") [history, problem] = [undefined, why];
  }
  isLoading = false;
  if (isShown) draw();
  if (isOutdated) void load();
}

function draw(): void {
  if (!view) return;
  drawFilter();
  drawState();
  const words = text.commits;
  const { problems } = words;
  const nothing = filter === "all" ? words.empty : filter === "main" ? words.noMain : words.noCard;
  note.textContent =
    folder === undefined
      ? text.preview.noFolder
      : problem
        ? problem === "no_git" || problem === "no_access" ? problems[problem] : problems.other
        : !history
          ? words.loading
          : history.commits.length === 0
            ? nothing
            : "";
  note.hidden = !note.textContent;
  more.hidden = !history?.has_more;
  list.element.hidden = !history?.commits.length;
  list.show(history ? entriesOf(history) : []);
}

function drawFilter(): void {
  const cards = (view?.board?.cards ?? []).filter(({ branch }) => branch !== null);
  const open = cards.filter(({ column }) => column !== "done");
  const done = cards.filter(({ column }) => column === "done").reverse();
  const options = [
    { value: "all", label: text.commits.all },
    { value: "main", label: history?.main ?? "main" },
    ...[...open, ...done].map(({ id, title }) => ({ value: `card-${id}`, label: title })),
  ];
  const value = typeof filter === "object" ? `card-${filter.card}` : filter;
  const now = JSON.stringify([options, value]);
  // Not every time, because the user may have just opened the list.
  if (now === choice.element.dataset.drawn) return;
  choice.element.dataset.drawn = now;
  choice.options = options;
  choice.value = value;
}

/** Where the user is: the branch, what is not in a commit, and how far the server is. */
function drawState(): void {
  const words = text.commits;
  state.hidden = !history;
  if (!history || !view) return;
  const { branch, head, upstream } = history;
  const size = view.together.source === "git" ? view.together.size : undefined;
  const now = JSON.stringify([branch, head, upstream, size]);
  if (now === state.dataset.drawn) return;
  state.dataset.drawn = now;
  const name = el("b", "", branch ?? words.detached(head?.slice(0, 7) ?? ""));
  const nodes: HTMLElement[] = [el("span", "", icon("branch"), name)];
  if (size && size.files > 0) {
    const files = button("", "", toCards);
    files.append(el("span", "", `${text.changes.card.files(size.files)}, ${words.uncommitted}`), drawLines(size));
    hint(files, words.toCards);
    nodes.push(files);
  } else if (size && head) nodes.push(el("span", "", words.clean));
  if (upstream) {
    const { name, ahead, behind } = upstream;
    const isSame = ahead === 0 && behind === 0;
    const distance = el("span", "", isSame ? words.same(name) : `↑${ahead} ↓${behind} ${name}`);
    hint(distance, isSame ? words.offline : `${words.distance(name, ahead, behind)} ${words.offline}`);
    nodes.push(distance);
  } else if (branch) nodes.push(el("span", "", words.noUpstream));
  state.replaceChildren(...nodes);
}

function entriesOf({ commits, cards: traced }: History): Entry[] {
  const cards = new Map((view?.board?.cards ?? []).map((card) => [card.id, card]));
  const places = new Map(traced.map((trace) => [trace.card, trace]));
  const titles = new Map(commits.map(({ id, title }) => [id, nameBranches(title, cards)]));
  // Whoever has something that is not in a commit is ahead of all commits.
  const drafts = traced.flatMap((trace) => {
    const card = cards.get(trace.card);
    return trace.is_dirty && card ? [draftOf(card, trace, titles)] : [];
  });
  /** The branches of the cards, where they end. */
  const ends = new Map<string, TracedCard[]>();
  for (const trace of traced) {
    if (trace.is_dirty && !trace.has_commits) continue;
    ends.set(trace.head, [...(ends.get(trace.head) ?? []), trace]);
  }
  const entries = commits.map((commit): Entry => {
    const { id, parents, is_main, is_edge, refs, author, time } = commit;
    const card = commit.card === null ? undefined : cards.get(commit.card);
    const isEnd = commit.card !== null && ends.get(id)?.some((trace) => trace.card === commit.card);
    // The branch at its end says for which card it was.
    const title = nameBranches(commit.title, cards, isEnd);
    const here = (ends.get(id) ?? []).flatMap((trace) => {
      const card = cards.get(trace.card);
      return card ? [{ card, trace }] : [];
    });
    const isHead = history?.head === id;
    const marks = here.map(({ card, trace }) => [card.title, ...describe(card, trace), factsOf(card, trace, titles)]);
    return {
      id,
      parents,
      isMain: is_main,
      mark: is_edge ? "edge" : parents.length > 1 ? "merge" : "commit",
      drawn: JSON.stringify([title, refs, isHead && history?.branch, marks, card && [card.worker, card.bot], shortTime(time)]),
      draw: () => [
        el(
          "span",
          "about",
          el("span", "title", title),
          ...here.map(({ card, trace }) => chipOf(card, trace, titles, card.title === title)),
          ...drawRefs(refs, isHead ? history!.branch : null),
        ),
        card ? drawBot(card) : el("span", "who", author),
        drawTime(time),
      ],
      open: (body) => openMoment(body, { commit: id }, id, [describeCommit(commit), ...(card ? [factsOf(card, places.get(card.id)!, titles)] : [])], parents.length > 1),
    };
  });
  return [...drafts, ...entries];
}

/** What a bot has done for a card, but not put into a commit yet. */
function draftOf(card: Card, trace: TracedCard, titles: Map<string, string>): Entry {
  return {
    id: `draft-${card.id}`,
    parents: [trace.head],
    isMain: false,
    mark: "draft",
    drawn: JSON.stringify([card.title, card.version, describe(card, trace), card.worker, card.bot]),
    draw: () => [
      el("span", "about", el("span", "title", card.title), chipOf(card, trace, titles, true)),
      drawBot(card),
      el("span", "when", text.commits.uncommitted),
    ],
    open: (body) => openMoment(body, { draft: card.id }, card.version ?? "", [factsOf(card, trace, titles)], false),
  };
}

/** How a card is doing, as on the board, or when it was accepted. */
function describe(card: Card, { entered }: TracedCard): [label: string, tone: string] {
  if (card.column === "done") return [text.commits.merged(card.base ?? "", entered === null ? "" : shortTime(entered)), "good"];
  const [state, tone] = describeCard(card);
  return [state || text.board.columns[card.column], tone];
}

/** The branch of a card. It has the title of the card instead of its name. */
function chipOf(card: Card, trace: TracedCard, titles: Map<string, string>, isKnown: boolean): HTMLElement {
  const [state, tone] = describe(card, trace);
  const name = isKnown ? [] : [el("span", "", card.title)];
  const chip = el("span", "ref", icon("branch"), ...name, el("span", `mood ${tone}`, state));
  hint(chip, `${text.commits.branchOf(card.title)} ${factsOf(card, trace, titles)}`);
  return chip;
}

/** That of the user comes first. For many, there is no room. */
function drawRefs(refs: Commit["refs"], current: string | null): HTMLElement[] {
  const all = [...refs].sort((one, other) => Number(other.name === current) - Number(one.name === current));
  const shown = all.length > MOST_REFS + 1 ? all.slice(0, MOST_REFS) : all;
  const chips = shown.map(({ name, is_remote }) =>
    el("span", `ref${is_remote ? " remote" : ""}${!is_remote && name === current ? " current" : ""}`, icon("branch"), el("span", "", name)),
  );
  if (shown.length === all.length) return chips;
  const rest = el("span", "ref rest", `+${all.length - shown.length}`);
  hint(rest, all.slice(shown.length).map(({ name }) => name).join(", "));
  return [...chips, rest];
}

/** Where a card comes from, and when it has got to the branch of the user. */
function factsOf(card: Card, { from, entered }: TracedCard, titles: Map<string, string>): string {
  const base = card.base ?? "";
  const words = text.commits;
  const start = from === null ? undefined : titles.get(from);
  return [
    start === undefined ? words.fromBefore(base) : words.from(base, start),
    card.column === "done" ? words.entered(base, entered === null ? "" : fullTime(entered)) : "",
  ].filter(Boolean).join(" ");
}

function drawBot(card: Card): HTMLElement {
  return el("span", "who", avatar(card.worker), el("span", "", card.bot === null ? text.talk.team : nameOf(card.worker)));
}

function drawTime(time: number): HTMLElement {
  const element = el("span", "when", shortTime(time));
  hint(element, fullTime(time));
  return element;
}

function describeCommit({ id, author, time }: Commit): string {
  return `${id.slice(0, 10)} · ${author} · ${fullTime(time)}`;
}

/** Git writes the names of branches into the titles of merges. For a card, the user knows its title. */
function nameBranches(title: string, cards: Map<number, Card>, isShort = false): string {
  if (!title.startsWith("Merge ")) return title;
  const names = new Map([...cards.values()].map((card) => [card.branch, card.title]));
  const known = (branch: string) => names.get(branch) ?? branch;
  const [, from, into] = title.match(/^Merge branch '([^']+)'(?: into (\S+))?$/) ?? [];
  if (from === undefined || (!names.has(from) && !names.has(into ?? ""))) return title;
  return `Merge: ${known(from)}${into === undefined || isShort ? "" : ` → ${known(into)}`}`;
}

/** Fills what is below a line of the list. `version` is different whenever the files are. */
function openMoment(body: HTMLElement, moment: Moment, version: string, facts: string[], isMerge: boolean): void {
  let there = opened.get(body);
  if (!there) {
    there = {
      files: new FileFolds((path) => tell<Diff | null>("moment_diff", { moment, path })),
      about: el("div", "trace"),
      note: el("p", "quiet"),
      loaded: "",
    };
    opened.set(body, there);
    body.append(there.about, there.note, there.files.element);
  }
  there.about.replaceChildren(...facts.map((fact) => el("p", "", fact)), ...(isMerge ? [el("p", "", text.commits.merge)] : []));
  void loadMoment(body, there, moment, version);
}

async function loadMoment(body: HTMLElement, there: Opened, moment: Moment, version: string): Promise<void> {
  const newest = `v${version}`;
  if (there.loaded === newest) return;
  const { note, files } = there;
  if (!there.loaded) [note.textContent, note.hidden] = [text.changes.loading, false];
  there.loaded = newest;
  const found = await tell<MomentChanges>("moment_changes", { moment }).catch(() => null);
  if (there.loaded !== newest) return;
  if (!found) there.loaded = "";
  const missing = files.show(found?.files ?? []);
  note.textContent = !found ? text.commits.failed : found.files.length === 0 ? text.commits.unchanged : missing > 0 ? text.changes.more(missing) : "";
  note.hidden = !note.textContent;
  body.querySelector(".message")?.remove();
  if (found?.body) there.about.after(el("p", "message", found.body));
}
