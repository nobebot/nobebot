import { button, el, find } from "./dom";
import { hint } from "./hint";
import { icon } from "./icons";
import { recall, remember } from "./own";
import { text } from "./text";

/** What the middle of the window shows, in this order in the bar at the left edge. */
const VIEWS = ["chat", "board", "changes", "skills"] as const;
export type View = (typeof VIEWS)[number];
/** The biggest number that fits at an icon. */
const MOST = 99;
/** In milliseconds. */
const SETTLES = 1000;

const followers: (() => void)[] = [];
let staying = 0;
let shown: View = VIEWS.find((name) => name === recall("view", sessionStorage)) ?? "chat";

const rows = VIEWS.map((name) => {
  /** Something to know about. */
  const news = el("i", "news");
  news.hidden = true;
  const count = el("span", "count");
  count.hidden = true;
  const row = button("", "", () => showView(name));
  row.append(icon(name), count, news);
  return { name, row, count, news };
});

export function setUpViews(): void {
  find("rail", HTMLElement).setAttribute("aria-label", text.rail);
  find("views", HTMLElement).append(...rows.map(({ row }) => row));
  for (const { name } of rows) markView(name, 0);
  draw();
}

export function currentView(): View {
  return shown;
}

export function showView(name: View): void {
  if (name === shown) return;
  shown = name;
  // Only until the app ends, because then the conversation is what matters first.
  remember("view", name, sessionStorage);
  draw();
  for (const act of followers) act();
}

/** Whoever goes to another conversation wants to see it. */
export function followPlace(): void {
  if (staying === 0) showView("chat");
}

/** Another folder or team can mean another conversation, but the user looks at something else. */
export async function stayDuring<T>(work: Promise<T>): Promise<T> {
  staying += 1;
  try {
    return await work;
  } finally {
    // The app tells the panel about it a bit later.
    setTimeout(() => (staying -= 1), SETTLES);
  }
}

/** Calls it whenever the user goes to another view. */
export function onView(act: () => void): void {
  followers.push(act);
}

/** A number at the icon, and what the user should know as a dot. The tooltip says both. */
export function markView(name: View, count: number, news = "", isWaiting = false): void {
  const view = rows.find((row) => row.name === name)!;
  view.count.hidden = count === 0;
  view.count.textContent = count > MOST ? `${MOST}+` : String(count);
  view.news.hidden = !news;
  view.news.classList.toggle("waiting", isWaiting);
  const title = text.views[name] + (count > 0 ? ` (${count})` : "");
  const label = news ? `${title}: ${news}` : title;
  view.row.setAttribute("aria-label", label);
  hint(view.row, label, "right");
}

function draw(): void {
  document.body.dataset.view = shown;
  for (const { name, row } of rows) {
    if (name === shown) row.setAttribute("aria-current", "page");
    else row.removeAttribute("aria-current");
  }
}
