import { bots, tell } from "./cast";
import { change, MAX_TEXT, MAX_TITLE } from "./card";
import { guard, leave, unsaved } from "./closing";
import { button, el, find, fit } from "./dom";
import { toggle } from "./rows";
import { text } from "./text";
import type { WriterProblem } from "./view";
import { cancelWriting, describeProblem, nextRequest } from "./writer";

/** What the boss proposes, before the user has agreed. */
interface Proposal {
  title: string;
  text: string;
  /** What it will probably change. */
  files: string[];
}

const dialog = find("plan-dialog", HTMLDialogElement);
const goal = el("textarea");
goal.id = "plan-goal";
goal.rows = 4;
goal.maxLength = MAX_TEXT;
goal.placeholder = text.board.plan.example;
goal.addEventListener("input", () => fit(goal));
const news = el("p", "problem");
news.setAttribute("role", "status");
/** The answer that the user waits for. */
let request: number | undefined;

/** The proposed cards, once they are there. */
let isProposed = false;

dialog.addEventListener("close", stop);
guard(dialog, () => unsaved(isProposed || goal.value.trim() !== ""));

/** Lets the boss split a goal into cards. Nothing gets on the board before the user agrees. */
export function openPlan(): void {
  goal.value = "";
  isProposed = false;
  news.textContent = "";
  showGoal();
}

function stop(): void {
  if (request !== undefined) cancelWriting(request);
  request = undefined;
}

function show(title: string, body: Node[], ...buttons: HTMLElement[]): void {
  const heading = el("h2", "", title);
  heading.id = "plan-title";
  dialog.replaceChildren(el("div", "sheet", heading, ...body), el("div", "buttons", ...buttons));
  if (!dialog.open) dialog.showModal();
}

function showGoal(): void {
  const { plan } = text.board;
  const label = el("label", "", plan.goal);
  label.htmlFor = goal.id;
  goal.readOnly = false;
  goal.removeAttribute("aria-busy");
  show(
    plan.title,
    [el("p", "", plan.help), el("div", "field", label, goal), news],
    button(plan.split, "primary", () => void ask()),
    button(text.cancel, "", () => leave(dialog)),
  );
  fit(goal);
  goal.focus();
}

async function ask(): Promise<void> {
  const { plan } = text.board;
  if (!goal.value.trim()) {
    news.className = "problem";
    news.textContent = plan.empty;
    return goal.focus();
  }
  const id = nextRequest();
  request = id;
  news.className = "about";
  news.textContent = plan.works;
  goal.readOnly = true;
  goal.setAttribute("aria-busy", "true");
  const cancel = button(text.writer.stop, "", () => {
    stop();
    news.textContent = "";
    showGoal();
  });
  const leaves = button(text.changes.close, "", () => leave(dialog));
  dialog.querySelector(".buttons")!.replaceChildren(cancel, leaves);
  cancel.focus();
  const { engine } = bots()[0]!;
  try {
    const cards = await tell<Proposal[]>("split_goal", { request: id, goal: goal.value });
    if (request !== id) return;
    request = undefined;
    showProposals(cards);
  } catch (error) {
    if (request !== id) return;
    request = undefined;
    news.className = "problem";
    news.textContent = describeProblem(error as WriterProblem, engine);
    showGoal();
  }
}

function showProposals(cards: Proposal[]): void {
  const { plan } = text.board;
  const rows = cards.map((card, index) => {
    const title = el("input");
    title.value = card.title;
    title.maxLength = MAX_TITLE;
    title.setAttribute("aria-label", text.board.form.title);
    const about = el("textarea");
    about.value = card.text;
    about.rows = 1;
    about.maxLength = MAX_TEXT;
    about.placeholder = text.board.form.text;
    about.setAttribute("aria-label", text.board.form.text);
    about.addEventListener("input", () => fit(about));
    const use = toggle(`plan-${index}`, true, count);
    use.setAttribute("aria-label", plan.use(index + 1));
    const shared = el("p", "quiet");
    const element = el("li", "", use, el("div", "", title, about, shared));
    title.addEventListener("input", count);
    return { title, about, use, element, shared, files: card.files };
  });
  const chosen = () => rows.filter(({ use, title }) => use.checked && title.value.trim());
  const add = button("", "primary", () => {
    const drafts = chosen().map(({ title, about, files }) => ({
      title: title.value.trim(),
      text: about.value.trim(),
      files,
      bot: null,
      player: null,
    }));
    change({ do: "add", cards: drafts });
    dialog.close();
  });
  function count(): void {
    for (const { use, element, shared, files } of rows) {
      element.classList.toggle("off", !use.checked);
      shared.textContent = files.length > 0 ? plan.files(files.join(", ")) : "";
    }
    add.textContent = plan.add(chosen().length);
    add.disabled = chosen().length === 0;
  }
  news.textContent = "";
  isProposed = true;
  show(
    plan.check,
    [el("p", "", plan.checkHelp), el("ol", "proposals", ...rows.map(({ element }) => element))],
    add,
    button(plan.back, "", showGoal),
    button(text.cancel, "", () => leave(dialog)),
  );
  for (const { about } of rows) fit(about);
  count();
  add.focus();
  dialog.querySelector(".sheet")!.scrollTop = 0;
}
