import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { guard } from "./closing";
import { button, el, find } from "./dom";
import { hint } from "./hint";
import { icon } from "./icons";
import { size } from "./install";
import { markdown } from "./markdown";
import { settings } from "./own";
import { fact, group, link, row, toggle } from "./rows";
import { text } from "./text";
import type { NewVersion, UpdateProblem, UpdateProgress } from "./view";

/** In the bar on the left, and only there while there is a new version. */
const opener = find("open-update", HTMLButtonElement);
const dialog = find("update", HTMLDialogElement);
let news: NewVersion | null = null;
/** Shows in the settings what is known now. */
let redraw = (): void => {};
let isWorking = false;
/** When it helps to do it by hand. Not after a wrong signature, because the file there is the same. */
const BY_HAND: UpdateProblem[] = ["cannot_write", "no_file", "failed"];

/** The app looks for new versions by itself, and the user decides what comes of it. */
export async function setUpUpdates(): Promise<void> {
  opener.append(icon("fetch"));
  opener.addEventListener("click", showUpdate);
  // To cancel takes a moment. The dialog stays open until then.
  const stop = { ...text.update.working, act: () => void cancel() };
  guard(dialog, () => (isWorking ? stop : undefined));
  // Listen first, so that nothing is lost.
  await listen<NewVersion | null>("new-version", ({ payload }) => show(payload));
  await listen<UpdateProgress>("update", ({ payload }) => showProgress(payload));
  show(await invoke<NewVersion | null>("new_version"));
}

function show(found: NewVersion | null): void {
  news = found;
  opener.hidden = !found;
  if (found) {
    const label = text.update.found(found.version);
    opener.setAttribute("aria-label", label);
    hint(opener, label, "right");
  }
  redraw();
}

/** For the page about the app. */
export function updateGroup(): HTMLElement {
  const { update } = text;
  const checks = toggle("look-for-updates", settings.looks_for_updates, (isOn) => {
    settings.looks_for_updates = isOn;
    void invoke("set_update_checks", { isOn });
  });
  const open = link("show-update", "", update.foundHelp, showUpdate);
  const check = link("check-update", update.check, "", () => void look(), "again");
  const said = check.querySelector("small")!;
  said.setAttribute("role", "status");
  const say = (words: string) => {
    said.textContent = words;
    said.hidden = words === "";
  };
  const look = async () => {
    check.disabled = true;
    say(update.checking);
    try {
      // The event comes as well, and shows what there is.
      const found = await invoke<NewVersion | null>("check_for_update");
      say(found ? "" : update.newest);
    } catch (error) {
      say(problemOf(error));
    }
    check.disabled = false;
  };
  redraw = () => {
    open.hidden = !news;
    if (news) open.querySelector("b")!.textContent = update.found(news.version);
  };
  redraw();
  return group(update.title, "", fact(text.about.version, "", settings.version), open, check, row(checks, ...update.checks));
}

function problemOf(error: unknown): string {
  return text.update.problems[error as UpdateProblem] ?? text.update.problems.failed;
}

function draw(mark: Parameters<typeof icon>[0], title: string, content: Node[], buttons: HTMLButtonElement[]): void {
  const heading = el("h2", "", icon(mark), title);
  heading.id = "update-title";
  dialog.replaceChildren(heading, ...content, el("div", "buttons", ...buttons));
  buttons[0]?.focus();
}

function showUpdate(): void {
  if (!news || dialog.open) return;
  const { update } = text;
  const { version, notes, by_hand } = news;
  const sheet = el("div", "sheet answer", notes.trim() ? markdown(notes) : el("p", "quiet", update.noNotes));
  // So that the keyboard can scroll it.
  sheet.tabIndex = 0;
  sheet.setAttribute("role", "region");
  sheet.setAttribute("aria-label", update.notes);
  const content = [
    el("p", "", update.current(settings.version)),
    el("h3", "", update.notes),
    sheet,
    el("p", "", by_hand ? update.byHand : update.help),
  ];
  const later = button(update.later, "", () => dialog.close());
  const go = by_hand ? downloads("primary") : button(update.go, "primary", () => void install(version));
  draw("fetch", update.found(version), content, [go, later]);
  dialog.showModal();
  go.focus();
}

/** Leads to the browser. The address is there for everybody who wants to go there on their own. */
function downloads(className = ""): HTMLButtonElement {
  const open = button(text.update.downloads, className, () => void invoke("open_downloads"));
  hint(open, "github.com/noberun/nobebot/releases/latest");
  return open;
}

async function install(version: string): Promise<void> {
  const { update } = text;
  isWorking = true;
  const bar = el("div", "progress", el("span"));
  bar.id = "update-progress";
  bar.setAttribute("role", "progressbar");
  bar.setAttribute("aria-labelledby", "update-title");
  const status = el("p", "", text.install.connecting);
  status.id = "update-status";
  const stop = button(text.cancel, "", () => void cancel());
  stop.id = "update-cancel";
  draw("fetch", update.found(version), [status, bar], [stop]);
  try {
    // If it works, this version ends, and the new one starts.
    await invoke("install_update");
  } catch (error) {
    isWorking = false;
    if (error === "cancelled") return dialog.close();
    draw("warning", text.install.failed, [el("p", "", problemOf(error))], [
      button(text.install.retry, "primary", () => void install(version)),
      ...(BY_HAND.includes(error as UpdateProblem) ? [downloads()] : []),
      button(text.approvals.close, "", () => dialog.close()),
    ]);
  }
}

async function cancel(): Promise<void> {
  document.getElementById("update-cancel")?.setAttribute("disabled", "");
  await invoke("cancel_update");
}

function showProgress(progress: UpdateProgress): void {
  const bar = document.getElementById("update-progress");
  const status = document.getElementById("update-status");
  if (!bar || !status) return;
  if (progress.stage === "install") {
    bar.removeAttribute("aria-valuenow");
    status.textContent = text.update.installing;
    // Now it is too late.
    document.getElementById("update-cancel")?.setAttribute("disabled", "");
  } else if (progress.size) {
    const percent = Math.floor((100 * progress.done) / progress.size);
    bar.setAttribute("aria-valuenow", String(percent));
    bar.style.setProperty("--done", `${percent}%`);
    status.textContent = text.install.downloading(size(progress.done), size(progress.size));
  }
}
