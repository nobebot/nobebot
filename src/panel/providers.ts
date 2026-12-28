import { invoke } from "@tauri-apps/api/core";
import { confirmClaude } from "./claude";
import { button, el, find } from "./dom";
import { hint } from "./hint";
import { icon, logo } from "./icons";
import { commandLine, installProvider } from "./install";
import type { Logo } from "./logos";
import { bots } from "./cast";
import { choice, group, row as setting, sign, tool } from "./rows";
import { text } from "./text";
import type { Engine, EngineState, SignInProblem } from "./view";

export const PROVIDERS: Engine[] = ["claude", "codex", "antigravity", "opencode"];
export type ProviderState = "ready" | "missing" | "off" | "signed_out" | "unknown";
/** At the first start, before the bots can work, or only to look at them. */
type Reason = "welcome" | "prepare" | "look";

const dialog = find("providers", HTMLDialogElement);
const states = new Map<Engine, EngineState>();
/** Where the user is about to sign in, or has to do it without us. */
const signIns = new Map<Engine, "opened" | "no_terminal">();
/** Whose commands are shown. */
const byHand = new Set<Engine>();
/** The question that is still open. */
let checking: Promise<void> | undefined;
let watcher = () => {};

export function markOf(provider: Engine): SVGSVGElement {
  return logo(provider satisfies Logo);
}

export function stateOf(provider: Engine): ProviderState {
  const state = states.get(provider);
  if (!state) return "unknown";
  if (!state.installed) return "missing";
  // Not every program says it.
  if (state.is_signed_in === false) return "signed_out";
  return state.is_on ? "ready" : "off";
}

/** Whether bots can work with it, as far as that is known. */
export function isUsable(provider: Engine): boolean {
  return ["ready", "unknown"].includes(stateOf(provider));
}

/** Calls it whenever more is known about them. */
export function watchProviders(act: () => void): void {
  watcher = act;
}

/** The name with what there is to know about it at once. */
export function nameOfProvider(provider: Engine): HTMLElement {
  const name = el("b", "", text.providers.names[provider]);
  return provider === "claude" ? el("span", "", name, " ", el("span", "tag", text.providers.experimental)) : el("span", "", name);
}

/** Looks what is installed. The user may have just changed that. */
export function checkProviders(): Promise<void> {
  checking ??= invoke<EngineState[]>("providers")
    .then((all) => {
      for (const state of all) states.set(state.engine, state);
      watcher();
    })
    .finally(() => (checking = undefined));
  return checking;
}

/** The same after the user was somewhere else. An answer that is on its way may be too old. */
async function lookAgain(): Promise<void> {
  await checking?.catch(() => {});
  await checkProviders();
  for (const [engine, state] of states) {
    if (state.is_signed_in || signIns.get(engine) === "opened") signIns.delete(engine);
  }
}

/** Looks again whenever the user comes back to the window, for as long as `isShown`. */
function followFocus(isShown: () => boolean, draw: () => void): void {
  const look = () => {
    if (isShown()) void lookAgain().then(() => isShown() && draw());
    else window.removeEventListener("focus", look);
  };
  window.addEventListener("focus", look);
}

/** A row for everyone, and a button to look again. `onDraw` is called with every change. */
function drawProviders(rows: HTMLElement, isNew = false, onDraw = () => {}): [draw: () => void, again: HTMLButtonElement] {
  const draw = () => {
    const focused = document.activeElement?.id;
    rows.replaceChildren(...PROVIDERS.map((provider) => row(provider, draw, isNew)));
    onDraw();
    if (!focused) return;
    const same = document.getElementById(focused);
    if (same) same.focus();
    else focusOn(focused.replace(/^(install|sign-in)-/, "") as Engine);
  };
  const again = tool("again", text.providers.again, async () => {
    again.disabled = true;
    await lookAgain().finally(() => (again.disabled = false));
    draw();
    again.focus();
  }, `${text.providers.again}\n${text.providers.listHelp}`);
  again.id = "check-providers";
  return [draw, again];
}

/** For the keyboard, after the button that the user has pressed is gone: what comes next for this provider. */
function focusOn(provider: Engine): void {
  if (document.activeElement && document.activeElement !== document.body) return;
  const next = ["install", "sign-in", "use"].map((id) => document.getElementById(`${id}-${provider}`));
  next.find((control) => control !== null)?.focus();
}

/** The same in the settings. */
export function providersPage(): HTMLElement[] {
  const page = group(text.providers.list, text.providers.help);
  const [draw, again] = drawProviders(page.querySelector<HTMLElement>(".group")!);
  const head = el("div", "head");
  page.prepend(head);
  head.append(page.querySelector("h4")!, again);
  draw();
  void checkProviders().then(draw);
  // Not before the page is there.
  requestAnimationFrame(() => followFocus(() => page.isConnected, draw));
  return [page];
}

/**
 * Lets the user install them and switch them on and off. Goes on when the user is done. Unless they only look, it answers
 * what the bots begin with, or nothing if they leave it for later.
 */
export async function configureProviders(reason: Reason = "look"): Promise<Engine | undefined> {
  const isWelcome = reason === "welcome";
  const isLook = reason === "look";
  const title = el("h2", "", icon(isWelcome ? "team" : "plug"), isWelcome ? text.providers.welcome : text.providers.title);
  title.id = "providers-title";
  /** What the user has picked, or else the best one. */
  let picked: Engine | undefined;
  let chosen: Engine | undefined;
  let begun: Engine | undefined;
  const close = () => dialog.close();
  const start = () => {
    begun = chosen;
    close();
  };
  const done = button(isLook ? text.settings.close : text.providers.start, "primary", isLook ? close : start);
  const rows = el("div", "group");
  const next = el("div", "next");
  next.setAttribute("role", "status");
  const [draw, again] = drawProviders(rows, !isLook, () => {
    if (isLook) return;
    const ready = readyOnes();
    chosen = picked && ready.includes(picked) ? picked : ready[0];
    done.disabled = !chosen;
    next.replaceChildren(drawNext(ready, chosen, (engine) => (picked = chosen = engine)));
  });
  again.classList.add("end");
  if (!isLook) {
    // Somebody new has to find it.
    again.classList.remove("square");
    again.append(el("span", "", text.providers.again));
  }
  const buttons = el("div", "buttons", done, again);
  if (!isLook) done.after(button(isWelcome ? text.providers.skip : text.cancel, "", close));
  draw();
  dialog.replaceChildren(
    title,
    el("p", "", isLook ? text.providers.help : text.providers.welcomeHelp),
    rows,
    ...(isLook ? [] : [next]),
    buttons,
  );
  dialog.showModal();
  const closed = new Promise((resolve) => dialog.addEventListener("close", resolve, { once: true }));
  // The user may come back from the terminal.
  followFocus(() => rows.isConnected, draw);
  await checkProviders();
  draw();
  await closed;
  // The settings have the same rows.
  dialog.replaceChildren();
  return begun;
}

/** Those that bots can work with. First the ones that are signed in for sure, then the one that the boss has. */
function readyOnes(): Engine[] {
  const rank = (engine: Engine) => (states.get(engine)?.is_signed_in ? 0 : engine === bots()[0]?.engine ? 1 : 2);
  return PROVIDERS.filter((engine) => stateOf(engine) === "ready").sort((one, other) => rank(one) - rank(other));
}

/** What the bots will begin with, or what is still missing. */
function drawNext(ready: Engine[], chosen: Engine | undefined, act: (engine: Engine) => void): HTMLElement {
  const { nothingYet, begin, beginWith, beginHelp } = text.providers;
  if (!chosen) return el("p", "", nothingYet);
  if (ready.length === 1) return el("p", "", `${begin(text.engines[chosen])} ${beginHelp}`);
  const names = Object.fromEntries(ready.map((engine) => [engine, text.engines[engine]])) as Record<Engine, string>;
  const select = choice("begin-with", names, chosen, act);
  return el("div", "group", setting(select.button, beginWith, beginHelp, select.element));
}

/**
 * Everything in one line: what is missing next, or the version and the switch. The rest is in the hint, and for screen
 * readers. `redraw` is for what changes more than this row. `isNew` is for users who do not know the programs yet.
 */
function row(provider: Engine, redraw: () => void, isNew: boolean): HTMLElement {
  const state = stateOf(provider);
  const known = states.get(provider);
  const all = [state === "missing" ? text.providers.states.missing : describeState(provider), ...(known ? describeProgram(known) : [])];

  const label = el("label", "provider", markOf(provider), nameOfProvider(provider));
  const short = state === "ready" ? "" : text.providers.short[state];
  const version = (known && known.installed?.version) ?? "";
  const detail = el("span", "detail", [version, short].filter(Boolean).join(" · "));
  const about = el("span", "hidden", all.join(" "));
  about.id = `about-${provider}`;
  const texts = el("div", "", label, detail, about);
  hint(texts, all.join("\n"));
  const line = el("div", "setting item", texts);
  line.classList.toggle("unusable", state === "off" || state === "unknown" || (state === "missing" && !known?.install));
  if (!known) return line;

  const { installed, install, offer } = known;
  const isSilent = state === "ready" && known.is_signed_in === null;
  const canSignIn = state === "signed_out" || isSilent;
  const notes = [
    isNew && install ? text.providers.accounts[provider] : "",
    isSilent ? text.providers.silent[provider] : "",
    !installed && !install ? text.install.noFile : "",
    installed?.standing === "older" && !offer ? text.install.byHand : "",
    canSignIn && signIns.get(provider) === "opened" ? text.providers.opened : "",
  ].filter(Boolean);
  const command = install?.command ?? (canSignIn ? known.sign_in : null);
  if (notes.length || command) line.classList.add("with-note");
  if (notes.length) {
    const note = el("p", "", notes.join(" "));
    if (signIns.has(provider)) note.setAttribute("role", "status");
    texts.append(note);
  }
  const actions = el("div", "actions");
  line.append(actions);
  if (command && canSignIn && signIns.get(provider) === "no_terminal") {
    const note = el("p", "", text.providers.noTerminal);
    note.setAttribute("role", "status");
    line.append(el("div", "by-hand", note, commandLine(command)));
  } else if (command) {
    line.append(doItByHand(provider, command));
  }
  // A newer version is usual, because the publishers install that one. The hint says that nobody has tried it here.
  if (installed && ["older", "unknown"].includes(installed.standing)) {
    actions.append(sign("warning", "warn", describeProgram(known)[0]!));
  }
  const act = async () => {
    const { isInstalled, wantsToSignIn } = await getProvider(known);
    if (isInstalled) await lookAgain();
    redraw();
    if (wantsToSignIn) await signIn(provider, redraw);
    focusOn(provider);
  };
  if (install) {
    actions.append(named(button(text.install.install, "small", () => void act()), "install", provider, text.install.install));
  } else if (offer) {
    const name = `${text.install.update}: ${text.providers.names[provider]}`;
    actions.append(named(tool("fetch", name, () => void act()), "install", provider, text.install.update));
  }
  if (canSignIn) {
    const action = button(text.providers.signIn, "small", () => {
      action.disabled = true;
      void signIn(provider, redraw).then(() => focusOn(provider));
    });
    actions.append(named(action, "sign-in", provider, text.providers.signIn));
  }
  // First things first: without an account, there is nothing to switch on.
  if (!installed || state === "signed_out") return line;

  const input = el("input");
  input.id = `use-${provider}`;
  input.type = "checkbox";
  input.setAttribute("role", "switch");
  input.checked = known.is_on;
  input.setAttribute("aria-describedby", about.id);
  hint(input, all.join("\n"));
  label.htmlFor = input.id;
  input.addEventListener("change", async () => {
    if (input.checked && known.is_experimental) {
      // Not before the user has agreed.
      input.checked = false;
      input.checked = await confirmClaude();
      input.focus();
      if (!input.checked) return;
    }
    switchProvider(known, input.checked);
    redraw();
  });
  actions.append(input);
  return line;
}

function named(control: HTMLButtonElement, id: string, provider: Engine, action: string): HTMLButtonElement {
  control.id = `${id}-${provider}`;
  control.setAttribute("aria-label", `${action}: ${text.providers.names[provider]}`);
  return control;
}

/** The command for those who would rather use their own terminal. */
function doItByHand(provider: Engine, command: string): HTMLElement {
  const summary = el("summary", "", text.providers.byHand, icon("right"));
  summary.id = `by-hand-${provider}`;
  const details = el("details", "by-hand", summary, commandLine(command));
  // It stays open when the row is drawn again.
  details.open = byHand.has(provider);
  details.addEventListener("toggle", () => {
    if (details.open) byHand.add(provider);
    else byHand.delete(provider);
  });
  return details;
}

/** Opens a terminal, where the program itself asks for everything. */
async function signIn(provider: Engine, redraw: () => void): Promise<void> {
  try {
    await invoke("open_sign_in", { engine: provider });
    signIns.set(provider, "opened");
  } catch (error) {
    if ((error as SignInProblem) === "not_installed") await lookAgain();
    else signIns.set(provider, "no_terminal");
  }
  redraw();
}

function switchProvider(state: EngineState, isOn: boolean): void {
  void invoke("set_provider", { engine: state.engine, enabled: isOn });
  states.set(state.engine, { ...state, is_on: isOn });
  watcher();
}

/** Installs or updates it. Who installs a program also wants to use it. */
async function getProvider(state: EngineState): Promise<{ isInstalled: boolean; wantsToSignIn: boolean }> {
  const isNew = !state.installed;
  if (isNew && state.is_experimental && !state.is_on && !(await confirmClaude())) return { isInstalled: false, wantsToSignIn: false };
  const result = await installProvider(state);
  if (result.isInstalled && isNew && !state.is_on) switchProvider(state, true);
  return result;
}

/** The version and the place. */
function describeProgram({ installed, tested }: EngineState): string[] {
  if (!installed) return [];
  const { version, standing, path } = installed;
  const { versions } = text.install;
  return [version === null || standing === "unknown" ? versions.unknown(tested) : versions[standing](version, tested), path];
}

export function describeState(provider: Engine): string {
  const state = stateOf(provider);
  if (state === "missing") return text.bot.missing[provider];
  if (state === "off" && states.get(provider)?.is_experimental) return text.providers.states.experiment;
  return text.providers.states[state as Exclude<ProviderState, "missing">];
}
