import { tell } from "./cast";
import { button, el, find } from "./dom";
import { icon } from "./icons";
import { text } from "./text";
import type { UndoPlan, UndoReport, UndoStep } from "./view";

const dialog = find("undo", HTMLDialogElement);

/** The conversation whose bots have done it, if it is not the shown one. */
let owner: { tab?: number } = {};
/** Answers to older questions do not count any more. */
let request = 0;
dialog.addEventListener("close", () => {
  request += 1;
});

/** The user looks at something else now. */
export function closeUndo(): void {
  dialog.close();
}

/** Asks before anything happens. Without a path, it is about the last task. */
export async function askToUndo(path: string | null, tab?: number): Promise<void> {
  const id = ++request;
  owner = tab === undefined ? {} : { tab };
  let plan: UndoPlan | null;
  try {
    plan = await tell<UndoPlan | null>("plan_undo", { ...owner, path });
  } catch {
    plan = null;
  }
  if (id !== request) return;
  if (!plan) return showMessage(text.undo.title, text.undo.notNow);
  if (plan.files.length === 0) return showMessage(text.undo.title, text.undo.nothing);
  if (path === null) askAboutTask(plan);
  else askAboutFile(plan, plan.files[0]!);
}

function askAboutFile({ id }: UndoPlan, file: UndoStep): void {
  const name = el("p", "target", file.path);
  const notes = drawNotes([file]);
  if (file.obstacle === "changed_since") {
    const body = [el("p", "", text.undo.changedSince), name, ...notes];
    return showQuestion(text.undo.changedTitle, body, text.undo.keepMine, {
      label: text.undo.anyway,
      style: "",
      act: () => void undo(id, true),
    });
  }
  if (file.obstacle) {
    return showMessage(text.undo.cannotTitle, text.undo.why[file.obstacle], name);
  }
  const body = [el("p", "", text.undo.actions[file.action]), name, ...notes];
  showQuestion(text.undo.fileTitle, body, text.cancel, {
    label: text.undo.agree,
    style: "",
    act: () => void undo(id, false),
  });
}

function askAboutTask({ id, files }: UndoPlan): void {
  const possible = files.filter(({ obstacle }) => !obstacle);
  const kept = files.filter(({ obstacle }) => obstacle);
  const body: Node[] = [];
  if (possible.length > 0) {
    const rows = possible.map((file) => drawRow(file.path, text.undo.short[file.action]));
    body.push(el("ul", "files", ...rows), ...drawNotes(possible));
  }
  if (kept.length > 0) {
    const rows = kept.map((file) => drawRow(file.path, text.undo.why[file.obstacle!]));
    body.push(el("h3", "", text.undo.keeps), el("ul", "files kept", ...rows));
  }
  body.push(el("p", "quiet", text.undo.limits));
  if (possible.length === 0) {
    return show(text.undo.cannotTitle, body, button(text.changes.close, "primary", closeUndo));
  }
  showQuestion(text.undo.taskTitle, body, text.cancel, {
    label: text.undo.agreeAll(possible.length),
    style: "",
    act: () => void undo(id, false),
  });
}

/** What the user should know about the files that will change. */
function drawNotes(files: UndoStep[]): Node[] {
  const notes: Node[] = [];
  if (files.some((file) => file.keeps_yours)) notes.push(el("p", "", text.undo.keepsYours));
  const commands = [...new Set(files.flatMap(({ during }) => during ?? []))];
  if (commands.length > 0) {
    const names = files.filter(({ during }) => during).map(({ path }) => path);
    const list = el("ul", "", ...commands.map((command) => el("li", "", el("code", "", command))));
    const about = files.length > 1 ? text.undo.duringSome(names.join(", ")) : text.undo.during;
    notes.push(el("div", "during", el("p", "", icon("warning"), el("span", "", about)), list));
  }
  return notes;
}

function drawRow(path: string, about: string): HTMLElement {
  return el("li", "", el("b", "", path), el("span", "", about));
}

async function undo(plan: number, force: boolean): Promise<void> {
  const id = ++request;
  let report: UndoReport;
  try {
    report = await tell<UndoReport>("undo", { ...owner, plan, force });
  } catch {
    if (id === request) showMessage(text.undo.title, text.undo.notNow);
    return;
  }
  if (id !== request) return;
  if (report.kept.length === 0) return dialog.close();
  // Something has changed since the question, or the user knows it already. In
  // any case they should see what is still there.
  const rows = report.kept.map(([path, why]) => drawRow(path, text.undo.why[why]));
  const body = [
    el("p", "", text.undo.done(report.done.length)),
    el("h3", "", text.undo.kept),
    el("ul", "files kept", ...rows),
  ];
  show(text.undo.partly, body, button(text.changes.close, "primary", closeUndo));
}

function showMessage(title: string, message: string, ...more: Node[]): void {
  const close = button(text.changes.close, "primary", closeUndo);
  show(title, [...more, el("p", "", message)], close);
}

function showQuestion(
  title: string,
  body: Node[],
  stay: string,
  { label, style, act }: { label: string; style: string; act: () => void },
): void {
  const agree = button(label, style, () => {
    // Only once.
    agree.disabled = true;
    act();
  });
  show(title, body, button(stay, "primary", closeUndo), agree);
}

function show(title: string, body: Node[], stay: HTMLElement, ...others: HTMLElement[]): void {
  const heading = el("h2", "", icon("undo"), title);
  heading.id = "undo-title";
  dialog.replaceChildren(heading, ...body, el("div", "buttons", stay, ...others));
  if (!dialog.open) dialog.showModal();
  stay.focus();
}
