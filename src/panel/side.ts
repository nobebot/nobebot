import { slideIn } from "../blur";
import { el, find } from "./dom";
import { hint } from "./hint";
import { icon } from "./icons";
import { recall, remember, settings } from "./own";
import { text } from "./text";
import { currentView, onView } from "./views";

/** The tabs on the right, in this order. Each needs a page in panel.html. */
const TABS = ["steps", "changes"] as const;
type TabId = (typeof TABS)[number];

/** Where the panel remembers that it is folded, also after a restart. */
const FOLDED = "side-folded";

const fold = find("fold", HTMLButtonElement);
const tabs = TABS.map((id) => {
  const count = el("span", "count");
  const button = el("button", "", text.side[id], count);
  button.type = "button";
  button.id = `tab-${id}`;
  button.setAttribute("role", "tab");
  button.setAttribute("aria-controls", `page-${id}`);
  const page = find(`page-${id}`, HTMLElement);
  page.setAttribute("aria-labelledby", button.id);
  return { id, button, count, page };
});
let shown: TabId = settings.show_steps ? "steps" : "changes";
let isFolded = recall(FOLDED) === "true";

export function setUpSide(): void {
  const list = find("tabs", HTMLElement);
  list.setAttribute("aria-label", text.side.label);
  list.append(...tabs.map(({ button }) => button));
  tabs.forEach(({ id, button }, index) => {
    button.addEventListener("click", () => open(id));
    button.addEventListener("keydown", (event) => {
      const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
      if (!step) return;
      event.preventDefault();
      const next = tabs[(index + step + tabs.length) % tabs.length]!;
      if (next.button.hidden) return;
      open(next.id);
      next.button.focus();
    });
  });
  fold.addEventListener("click", () => setFolded(!isFolded));
  onView(draw);
  draw();
}

/** For those who want to look at one of the pages, also if it is folded. */
export function openSide(id: TabId): void {
  setFolded(false);
  open(id);
  tabs.find((tab) => tab.id === id)!.button.focus();
}

/** The user may not want to see what the bots do, step by step. */
export function showSteps(): void {
  open(settings.show_steps ? "steps" : "changes");
}

function open(id: TabId): void {
  shown = id;
  draw();
}

function setFolded(value: boolean): void {
  const isOpened = isFolded && !value;
  isFolded = value;
  remember(FOLDED, String(value));
  draw();
  if (isOpened) slideIn(find("side", HTMLElement), "right");
}

function draw(): void {
  document.body.classList.toggle("folded", isFolded);
  const label = isFolded ? text.side.unfold : text.side.fold;
  fold.replaceChildren(icon(isFolded ? "left" : "right"));
  fold.setAttribute("aria-label", label);
  hint(fold, label);
  fold.setAttribute("aria-expanded", String(!isFolded));
  // As a view of its own, it takes the place of the conversation, see views.ts.
  const isAlone = currentView() === "changes";
  for (const { id, button, page } of tabs) {
    const isShown = id === (isAlone ? "changes" : shown);
    button.setAttribute("aria-selected", String(isShown));
    button.tabIndex = isShown ? 0 : -1;
    page.hidden = !isShown;
    button.hidden = id === "steps" && !settings.show_steps;
  }
}

/** A number next to the name of a tab. */
export function setCount(id: TabId, count: number): void {
  const label = count > 0 ? String(count) : "";
  tabs.find((tab) => tab.id === id)!.count.textContent = label;
}
