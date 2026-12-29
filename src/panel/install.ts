import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { guard } from "./closing";
import { button, el, find } from "./dom";
import { icon } from "./icons";
import { language, text } from "./text";
import type { EngineState, InstallFailure, InstallProgress, Instructions, Offer } from "./view";

const dialog = find("install", HTMLDialogElement);
/** Shows that something is going on, also when the installer says nothing. */
let clock: number | undefined;

/** Says what will be run and where it comes from, and does it when the user agrees. */
export async function installProvider(state: EngineState): Promise<{ isInstalled: boolean; wantsToSignIn: boolean }> {
  const result = { isInstalled: false, wantsToSignIn: false };
  const { install, offer } = state;
  if (!install && !offer) return result;
  let isWorking = false;
  const stopListening = await listen<InstallProgress>("install", ({ payload }) => {
    if (isWorking) showProgress(payload, offer);
  });
  // To cancel takes a moment. The dialog stays open until then.
  const stop = { ...text.install.working, act: () => void cancel() };
  guard(dialog, () => (isWorking ? stop : undefined));
  const closed = new Promise<void>((resolve) => {
    dialog.addEventListener("close", () => resolve(), { once: true });
  });

  const work = async () => {
    isWorking = true;
    drawWork(state);
    try {
      await invoke("install_provider", { engine: state.engine });
      result.isInstalled = true;
      drawEnd(state, () => {
        result.wantsToSignIn = true;
        dialog.close();
      });
    } catch (error) {
      // Without an answer of the app, there is only what the system says.
      const failure = typeof error === "object" ? error as InstallFailure : undefined;
      const { problem, detail } = failure ?? { problem: "installer_failed", detail: String(error) } satisfies InstallFailure;
      if (problem === "cancelled") dialog.close();
      else drawProblem(problem, detail, () => void work());
    } finally {
      isWorking = false;
      window.clearInterval(clock);
    }
  };
  if (install) drawInstructions(state, install, () => void work());
  else if (offer) drawQuestion(state, offer, () => void work());
  dialog.showModal();
  dialog.querySelector<HTMLElement>(".buttons button")?.focus();
  await closed;
  stopListening();
  return result;
}

function draw(mark: Parameters<typeof icon>[0], title: string, content: Node[], buttons: HTMLButtonElement[]): void {
  const heading = el("h2", "", icon(mark), title);
  heading.id = "install-title";
  dialog.replaceChildren(heading, ...content, el("div", "buttons", ...buttons));
  buttons[0]?.focus();
}

function facts(all: [name: string, value: string | Node][]): HTMLElement {
  return el("dl", "facts", ...all.flatMap(([name, value]) => [el("dt", "", name), el("dd", "", value)]));
}

/** For a program that is not there: the installer of its publisher. */
function drawInstructions(state: EngineState, { command, sources, docs, target, size: bytes }: Instructions, go: () => void): void {
  const { install } = text;
  const content = [
    el("p", "", install.official),
    facts([
      [install.runs, el("code", "", command)],
      [install.source, sources.join(", ")],
      ...(bytes ? [[install.size, install.about(size(bytes))] as [string, string]] : []),
      [install.target, target],
      [install.docs, docs],
    ]),
    el("p", "quiet", install.changes),
  ];
  draw("down", install.askNew(text.engines[state.engine]), content, [
    button(install.go, "primary", go),
    button(text.cancel, "", () => dialog.close()),
  ]);
}

/** For an older program: the tested version. */
function drawQuestion(state: EngineState, offer: Offer, go: () => void): void {
  const { install } = text;
  const check = offer.way === "npm" ? install.npmCheck : install.checks[state.engine];
  const content: Node[] = [
    el("p", "", install.help),
    facts([
      [install.source, offer.source],
      [install.size, size(offer.size)],
      [install.target, offer.target],
      [install.check, offer.signer ? `${check} ${install.signer(offer.signer)}` : check],
    ]),
  ];
  if (offer.is_big_step) content.push(el("p", "problem", install.bigStep));
  draw("down", install.askUpdate(text.engines[state.engine], state.tested), content, [
    button(install.download, "primary", go),
    button(text.cancel, "", () => dialog.close()),
  ]);
}

function drawWork({ engine, install, offer, tested }: EngineState): void {
  const bar = el("div", "progress", el("span"));
  bar.id = "install-progress";
  bar.setAttribute("role", "progressbar");
  bar.setAttribute("aria-labelledby", "install-title");
  const status = el("p", "", install ? text.install.runsNow : offer?.way === "npm" ? text.install.npm : text.install.connecting);
  status.id = "install-status";
  const said = el("p", "said");
  said.id = "install-said";
  const time = el("span", "time");
  const start = Date.now();
  const tick = () => (time.textContent = text.install.time(Math.floor((Date.now() - start) / 1000)));
  tick();
  window.clearInterval(clock);
  clock = window.setInterval(tick, 1000);
  const stop = button(text.cancel, "", () => void cancel());
  stop.id = "install-cancel";
  const name = install ? text.engines[engine] : `${text.engines[engine]} ${tested}`;
  draw("down", `${install ? text.install.install : text.install.update}: ${name}`, [status, bar, el("div", "going", said, time)], [stop]);
}

async function cancel(): Promise<void> {
  document.getElementById("install-cancel")?.setAttribute("disabled", "");
  const status = document.getElementById("install-status");
  if (status) status.textContent = text.install.stopping;
  await invoke("cancel_install");
}

function showProgress(progress: InstallProgress, offer: Offer | null): void {
  const bar = document.getElementById("install-progress");
  const status = document.getElementById("install-status");
  const said = document.getElementById("install-said");
  if (!bar || !status || !said) return;
  const show = (percent: number) => {
    bar.setAttribute("aria-valuenow", String(percent));
    bar.style.setProperty("--done", `${percent}%`);
  };
  switch (progress.stage) {
    case "download":
      show(Math.floor((100 * progress.done) / progress.size));
      status.textContent = text.install.downloading(size(progress.done), size(progress.size));
      return;
    case "part":
      return show(progress.percent);
    case "say":
      // Whatever comes after a download takes as long as it takes.
      bar.removeAttribute("aria-valuenow");
      said.textContent = progress.line;
      return;
    case "install":
      bar.removeAttribute("aria-valuenow");
      status.textContent = offer?.way === "npm" ? text.install.npm : text.install.installing;
      // Now it is too late.
      document.getElementById("install-cancel")?.setAttribute("disabled", "");
  }
}

function drawEnd({ engine, install, tested }: EngineState, signIn: () => void): void {
  const name = text.engines[engine];
  if (!install) {
    const close = button(text.settings.close, "primary", () => dialog.close());
    return draw("done", text.install.updated(name, tested), [], [close]);
  }
  const isFree = engine === "opencode";
  const start = button(text.providers.signIn, isFree ? "" : "primary", signIn);
  const later = button(isFree ? text.install.free : text.install.later, isFree ? "primary" : "", () => dialog.close());
  const about = isFree ? text.providers.silent.opencode : text.install.signInNext;
  draw("done", text.install.done(name), [el("p", "", about)], isFree ? [later, start] : [start, later]);
}

function drawProblem(problem: InstallFailure["problem"], detail: string | null, again: () => void): void {
  const { install } = text;
  const content: Node[] = [el("p", "", problem === "missing_tool" ? install.missingTool(detail ?? "") : install.problems[problem])];
  if (detail && problem !== "missing_tool") {
    const said = el("details", "output", el("summary", "", install.said, icon("right")), el("pre", "", detail));
    content.push(said);
  }
  draw("warning", install.failed, content, [
    button(install.retry, "primary", again),
    button(text.approvals.close, "", () => dialog.close()),
  ]);
}

/** A command for the terminal of the user, with a button to copy it. */
export function commandLine(command: string): HTMLElement {
  const copy = button(text.install.copy, "", async () => {
    try {
      await navigator.clipboard.writeText(command);
      copy.textContent = text.install.copied;
    } catch {
      // Then it is ready for the menu or the keyboard.
      getSelection()?.selectAllChildren(line);
    }
  });
  const line = el("code", "", command);
  return el("div", "command", line, copy);
}

export function size(bytes: number): string {
  const format = new Intl.NumberFormat(language === "polish" ? "pl" : "en", {
    style: "unit",
    unit: "megabyte",
    maximumFractionDigits: 0,
  });
  return format.format(bytes / 1e6);
}
