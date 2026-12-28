import { botOf, bots, nameOf } from "./cast";
import { el } from "./dom";
import { icon } from "./icons";
import { drawItem } from "./items";
import { avatarOf } from "./live";
import { markdown, summary } from "./markdown";
import { text } from "./text";
import type { Item, Update } from "./view";

type Order = Extract<Item, { type: "order" }>;
/** A task, and what the bot has said while it worked on it. */
interface Task {
  order: Order;
  messages: string[];
}

/** Everything in the conversation. The app only sends what is new. */
const all: Item[] = [];
/** What the panel shows for it, from top to bottom. */
let shown: { item: Item | undefined; card: Card | undefined; element: HTMLElement }[] = [];

/** Another conversation. */
export function forgetItems(): void {
  shown = [];
}

/** The last one from the user. */
export function lastMessage(): string {
  return all.findLast((item) => item.type === "user")?.text ?? "";
}

/** Shows the conversation. Leaves alone what is the same as before. */
export function showItems(list: HTMLElement, update: Update): void {
  all.splice(update.first, Infinity, ...update.items);
  const next: typeof shown = [];
  for (const part of group(all)) {
    const before = shown[next.length];
    if (Array.isArray(part)) {
      const card = before?.card ?? new Card();
      next.push({ item: undefined, card, element: card.element });
      card.show(part, update, part.at(-1)!.order === lastOrder());
    } else if (before?.item === part) {
      next.push(before);
    } else {
      next.push({ item: part, card: undefined, element: drawItem(part) });
    }
  }
  shown = next;
  const elements = new Set<Element>(next.map(({ element }) => element));
  for (const element of [...list.children]) if (!elements.has(element)) element.remove();
  next.forEach(({ element }, index) => {
    if (list.children[index] !== element) list.insertBefore(element, list.children[index] ?? null);
  });
}

function lastOrder(): Order | undefined {
  return all.findLast((item) => item.type === "order");
}

/**
 * Collects the tasks that belong to one message of the user, with everything
 * that the bots have said about them, where the first one was.
 */
function group(items: Item[]): (Exclude<Item, Order> | Task[])[] {
  const boss = bots()[0]?.id;
  const parts: (Exclude<Item, Order> | Task[])[] = [];
  let tasks: Task[] | undefined;
  for (const item of items) {
    if (item.type === "order") {
      if (!tasks) parts.push((tasks = []));
      tasks.push({ order: item, messages: [] });
      continue;
    }
    const task = tasks?.at(-1);
    if (item.type === "agent" && item.bot !== boss && item.bot === task?.order.to) {
      task.messages.push(item.text);
      continue;
    }
    if (item.type === "user") tasks = undefined;
    parts.push(item);
  }
  return parts;
}

/** What the team does about one message of the user. */
class Card {
  readonly element: HTMLElement;
  #title = el("span");
  #count = el("span", "count");
  #rows: Row[] = [];

  constructor() {
    this.element = el("section", "card tasks", el("h2", "", this.#title, this.#count));
  }

  show(tasks: Task[], update: Update, isLast: boolean): void {
    const isWorking = isLast && update.phase !== "ready" && update.place === null;
    const reports = tasks.filter(({ order }) => order.report !== null).length;
    const isInterrupted = tasks.at(-1)!.order.report === null;
    const { card } = text;
    this.#title.textContent = isWorking ? card.working : isInterrupted ? card.interrupted : card.done;
    this.#count.textContent = card.reports(reports, tasks.length);
    while (this.#rows.length > tasks.length) this.#rows.pop()!.element.remove();
    tasks.forEach((task, index) => {
      if (!this.#rows[index]) {
        this.#rows[index] = new Row();
        this.element.append(this.#rows[index].element);
      }
      const isActive = isWorking && index === tasks.length - 1 && update.active === task.order.to;
      this.#rows[index].show(task, isActive ? (update.waiting ? "waiting" : "working") : undefined);
    });
  }
}

/** One task. A click shows all of it, and the whole report. */
class Row {
  // Never drawn anew, so that it stays open and keeps the focus.
  readonly element = el("details");
  #summary = el("summary");
  #body = el("div", "about-task");
  #drawn = "";

  constructor() {
    this.element.append(this.#summary, this.#body);
  }

  show({ order, messages }: Task, work: "waiting" | "working" | undefined): void {
    const bot = botOf(order.to);
    const name = nameOf(bot);
    const now = JSON.stringify([order, messages, work, name, bot.shape, bot.color]);
    if (now === this.#drawn) return;
    this.#drawn = now;
    const { card } = text;
    const state = order.report !== null ? "reported" : (work ?? "missing");
    const mark = { reported: "done", missing: "warning", waiting: "warning", working: "other" } as const;
    const said = order.report ?? messages.at(-1);
    const line = summary(said || order.text);
    this.#summary.replaceChildren(
      avatarOf(bot),
      el("div", "", el("b", "", name), el("span", "line", line)),
      el("span", `state ${state}`, card.states[state], icon(mark[state])),
      el("span", "arrow", icon("right")),
    );
    const answers = messages.map((message) => el("div", "answer", markdown(message)));
    this.#body.replaceChildren(
      el("h3", "", card.task),
      el("div", "answer", markdown(order.text)),
      ...(answers.length > 0 ? [el("h3", "", card.said), ...answers] : []),
    );
  }
}
