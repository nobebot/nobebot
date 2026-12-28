import { invoke } from "@tauri-apps/api/core";
import { COLORS } from "../../assets/shapes";
import { avatar } from "../figure";
import { newLook } from "../new-look";
import { defaultName } from "./cast";
import { guard, leave, unsaved } from "./closing";
import { button, el, find, fit } from "./dom";
import { TeamDraft, worksWithoutTools, type Drafted } from "./draft";
import { shapes } from "./look";
import { choosePlayer, forgetModels, nameOfPlayer, takeModelField, watchModels } from "./models";
import { settings } from "./own";
import { pickPlace } from "./picker";
import { checkProviders, stateOf } from "./providers";
import { group, row, toggle, tool } from "./rows";
import { Select } from "./select";
import { text } from "./text";
import { agreeOn } from "./trust";
import type { Engine, FolderProblem, KnownFolder, Player, Role, TeamProposal, WriterProblem } from "./view";
import { cancelWriting, describeProblem, nextRequest } from "./writer";

/** Must match those in src-tauri/src/panel/recruit.rs. */
const MAX_GOAL = 4000;
const MAX_CHANGE = 1000;
const MAX_WHY = 300;
const ENGINES: readonly Engine[] = ["claude", "codex", "opencode", "antigravity"];
const ROLES: readonly Role[] = ["builder", "tester", "reviewer", "designer", "custom"];
const OTHER = "other";

const words = text.recruit;
const dialog = find("recruit-dialog", HTMLDialogElement);
const draft = new TeamDraft((others) => newLook(others, { shapes, colors: COLORS }));

const goal = el("textarea");
goal.id = "recruit-goal";
goal.rows = 4;
goal.maxLength = MAX_GOAL;
goal.placeholder = words.example;
goal.addEventListener("input", () => fit(goal));
const news = el("p", "problem");
news.setAttribute("role", "status");

/** What the model gets to know about, and where the team begins. */
let folder: string | null = null;
let folders: KnownFolder[] = [];
const place = new Select("recruit-folder", (path) => void chooseFolder(path));

/** Who puts the team together. */
let planner: Player = settings.new_bot;
/** What the model got to know the last time, and what was left out of its answer. */
let last: Pick<TeamProposal, "read" | "twice" | "dropped"> = { read: null, twice: 0, dropped: 0 };
/** What the user has called the team. Otherwise the model does. */
let ownName = "";
/** The bot that the user changes. */
let open: number | undefined;
/** The answer that the user waits for. */
let request: number | undefined;

dialog.addEventListener("close", () => {
  stop();
  watchModels(undefined);
  forgetModels();
  // The model field may be needed somewhere else.
  dialog.replaceChildren();
});

guard(dialog, () => unsaved(goal.value.trim() !== "" || !draft.isEmpty));

/** Lets a model propose a team for what the user needs. Nothing is created before they agree. */
export async function describeTeam(name: string): Promise<void> {
  draft.bots = [];
  ownName = name;
  draft.shared = null;
  goal.value = "";
  news.textContent = "";
  folder = null;
  planner = settings.new_bot;
  [folders] = await Promise.all([invoke<KnownFolder[]>("known_folders"), checkProviders()]);
  // The one from the settings may not be able to do this.
  const canPlan = (engine: Engine) => worksWithoutTools(engine) && stateOf(engine) === "ready";
  const other = ENGINES.find(canPlan);
  if (!canPlan(planner.engine) && other) planner = { engine: other, model: null, effort: null };
  watchModels(() => draft.isEmpty || showSummaries());
  showGoal();
}

function stop(): void {
  if (request !== undefined) cancelWriting(request);
  request = undefined;
}

function show(title: string, body: Node[], ...buttons: HTMLElement[]): void {
  const heading = el("h2", "", title);
  heading.id = "recruit-title";
  dialog.replaceChildren(el("div", "sheet", heading, ...body), el("div", "buttons", ...buttons));
  if (!dialog.open) dialog.showModal();
}

function cancel(): HTMLButtonElement {
  return button(text.cancel, "", () => leave(dialog));
}

/** Why an engine cannot put a team together. */
function whyNot(engine: Engine): string {
  return worksWithoutTools(engine) ? "" : words.cannot[engine];
}

/** The first page: what the user needs, and who puts the team together. */
function showGoal(): void {
  const label = el("label", "", words.goal);
  label.htmlFor = goal.id;
  goal.readOnly = false;
  goal.removeAttribute("aria-busy");
  const propose = button(words.propose, "primary", () => void ask());
  const usePlanner = (player: Player) => {
    planner = player;
    propose.disabled = whyNot(player.engine) !== "";
    if (draft.shared) draft.shared = player;
  };
  const model = takeModelField(words.planner, usePlanner, whyNot);
  const shared = toggle("recruit-shared", draft.shared !== null, (isOn) => (draft.shared = isOn ? planner : null));
  drawFolders();
  const buttons = [propose, cancel()];
  // The proposal is still there.
  if (!draft.isEmpty) buttons.splice(1, 0, button(words.toProposal, "", showProposal));
  show(
    words.title,
    [
      el("p", "", words.help),
      el("div", "field", label, goal),
      model,
      group(
        "",
        "",
        row(place.button, ...words.folder, place.element),
        row(shared, words.shared, words.sharedFirst),
      ),
      news,
    ],
    ...buttons,
  );
  choosePlayer(planner);
  usePlanner(planner);
  fit(goal);
  goal.focus();
}

function drawFolders(): void {
  const usable = folders.filter(({ exists, trusted, access, limit }) => exists && trusted && (limit?.access ?? access) !== "closed");
  const options = usable.map(({ path, name }) => {
    // Several can have the same name.
    const isTwin = usable.some((other) => other.path !== path && other.name === name);
    return { value: path, label: isTwin ? path : name };
  });
  if (folder && !options.some(({ value }) => value === folder)) {
    options.unshift({ value: folder, label: folder.split(/[\\/]/).filter(Boolean).at(-1) ?? folder });
  }
  place.options = [{ value: "", label: words.noFolder }, ...options, { value: OTHER, label: words.otherFolder }];
  place.value = folder ?? "";
}

/** The user has to trust it before anybody gets to know something about it. */
async function chooseFolder(path: string): Promise<void> {
  const before = folder;
  news.textContent = "";
  try {
    const chosen = path === OTHER ? await pickPlace(before) : path;
    if (chosen === "") folder = null;
    else if (chosen && (await agreeOn(chosen))) folder = chosen;
  } catch (error) {
    folder = before;
    complain(text.folders.problems[error as FolderProblem] ?? text.folders.problems.failed);
  }
  drawFolders();
}

function complain(problem: string): void {
  news.className = "problem";
  news.textContent = problem;
  news.scrollIntoView({ block: "nearest" });
}

/** Asks the model, for a new team or, with `change`, for another version of this one. */
async function ask(change = ""): Promise<void> {
  if (!goal.value.trim()) {
    complain(words.empty);
    return goal.focus();
  }
  const id = nextRequest();
  request = id;
  const back = change ? showProposal : showGoal;
  news.className = "about";
  news.textContent = change ? words.changes : words.works;
  const sheet = dialog.querySelector<HTMLElement>(".sheet")!;
  // Nobody changes what the model works with.
  sheet.inert = true;
  sheet.setAttribute("aria-busy", "true");
  const wait = button(text.writer.stop, "", () => {
    stop();
    news.textContent = "";
    back();
  });
  dialog.querySelector(".buttons")!.replaceChildren(wait, button(text.changes.close, "", () => leave(dialog)), news);
  wait.focus();
  try {
    const wish = draft.wish(goal.value, folder, planner, change);
    const proposal = await invoke<TeamProposal>("propose_team", { request: id, wish });
    if (request !== id) return;
    request = undefined;
    news.textContent = "";
    last = proposal;
    open = undefined;
    wanted.value = "";
    if (!change) draft.name = ownName;
    draft.take(proposal);
    showProposal();
  } catch (error) {
    if (request !== id) return;
    request = undefined;
    back();
    complain(describeProblem(error as WriterProblem, planner.engine));
  }
}

const teamName = el("input");
teamName.id = "recruit-name";
teamName.maxLength = 32;
teamName.addEventListener("input", () => {
  draft.name = ownName = teamName.value;
  news.textContent = "";
});
const wanted = el("input");
wanted.id = "recruit-change";
wanted.maxLength = MAX_CHANGE;
wanted.placeholder = words.changeExample;
const list = el("ul", "recruits");
const sharedPlace = el("div", "player");

/** The second page: the team as the model proposes it, which the user can change. */
function showProposal(): void {
  const label = el("label", "", text.team.name);
  label.htmlFor = teamName.id;
  teamName.value = draft.name;
  const changeLabel = el("label", "", words.change);
  changeLabel.htmlFor = wanted.id;
  const redo = el("button", "", words.redo);
  const again = el("form", "field", changeLabel, el("div", "again", wanted, redo));
  again.addEventListener("submit", (event) => {
    event.preventDefault();
    if (wanted.value.trim()) void ask(wanted.value);
    else wanted.focus();
  });
  const shared = toggle("recruit-shared", draft.shared !== null, (isOn) => {
    // Everybody gets back what they had before when it is switched off.
    draft.shared = isOn ? planner : null;
    open = undefined;
    drawBots();
    drawShared();
  });
  show(
    words.check,
    [
      el("p", "", words.checkHelp),
      el("div", "field", label, teamName),
      list,
      ...describeRest().map((line) => el("p", "quiet", line)),
      again,
      news,
      group("", "", row(shared, words.shared, words.sharedHelp), sharedPlace),
    ],
    button(words.create, "primary", () => void create()),
    button(words.back, "", () => {
      news.textContent = "";
      showGoal();
    }),
    cancel(),
  );
  drawBots();
  drawShared();
  dialog.querySelector(".sheet")!.scrollTop = 0;
  dialog.querySelector<HTMLElement>(".primary")!.focus();
}

/** What the user should know about the proposal as a whole. */
function describeRest(): string[] {
  const { read, twice, dropped } = last;
  return [
    twice > 0 ? words.twice(twice) : "",
    dropped > 0 ? words.dropped(dropped) : "",
    read ? words.read(read.names, read.total, read.configs) : "",
  ].filter(Boolean);
}

function drawShared(): void {
  sharedPlace.hidden = draft.shared === null;
  if (!draft.shared) return sharedPlace.replaceChildren();
  sharedPlace.replaceChildren(
    takeModelField(undefined, (player) => {
      draft.shared = player;
      showSummaries();
    }),
  );
  choosePlayer(draft.shared);
}

function drawBots(): void {
  list.replaceChildren(...draft.bots.map((bot) => (bot.id === open ? drawForm(bot) : drawBot(bot))));
  showSummaries();
}

function nameOf(bot: Drafted): string {
  return bot.name || defaultName(bot.role);
}

/** When the names of the models are known, or somebody has got another one. */
function showSummaries(): void {
  for (const bot of draft.bots) {
    const line = list.querySelector(`[data-player="${bot.id}"]`);
    if (line) line.textContent = `${text.roles[bot.role]} · ${nameOfPlayer(draft.playerOf(bot))}`;
  }
}

function drawBot(bot: Drafted): HTMLElement {
  const player = el("span", "detail");
  player.dataset.player = String(bot.id);
  const about = el("div", "", el("b", "", nameOf(bot)), player, el("p", "", bot.why || words.usual[bot.role]));
  if (bot.role === "custom") about.append(el("p", "remark", words.custom));
  if (bot.missed !== null && !draft.shared) {
    about.append(el("p", "remark warn", bot.missed ? words.missed(bot.missed) : words.unsaid));
  }
  const edit = tool("edit", words.edit(nameOf(bot)), () => {
    open = bot.id;
    drawBots();
    list.querySelector<HTMLElement>("input")?.focus();
  });
  edit.id = `recruit-edit-${bot.id}`;
  const actions = el("div", "actions", edit);
  if (bot.role !== "boss") {
    // Nothing is lost for good, because nothing is there yet.
    const remove = tool("trash", words.remove(nameOf(bot)), () => {
      const index = draft.bots.indexOf(bot);
      draft.remove(bot.id);
      drawBots();
      const next = draft.bots[Math.min(index, draft.bots.length - 1)]!;
      document.getElementById(`recruit-edit-${next.id}`)?.focus();
    });
    remove.classList.add("remove");
    actions.append(remove);
  }
  return el("li", "", avatar(bot.look), about, actions);
}

/** Only one at a time, because there is only one field for the model. */
function drawForm(bot: Drafted): HTMLElement {
  const name = el("input");
  name.id = "recruit-bot-name";
  name.maxLength = 32;
  name.value = bot.name;
  name.placeholder = defaultName(bot.role);
  name.addEventListener("input", () => draft.change(bot.id, { name: name.value.trim() }));
  const why = el("textarea");
  why.id = "recruit-bot-why";
  why.rows = 2;
  why.maxLength = MAX_WHY;
  why.value = bot.why;
  why.placeholder = words.usual[bot.role];
  why.addEventListener("input", () => {
    draft.change(bot.id, { why: why.value.trim() });
    fit(why);
  });
  const may = el("p", "remark");
  const showRole = () => {
    may.textContent = bot.role === "custom" ? words.custom : text.bot.permissions[bot.role];
    name.placeholder = defaultName(bot.role);
    why.placeholder = words.usual[bot.role];
  };
  const pair = el("div", "pair", field(text.bot.name, name));
  if (bot.role !== "boss") {
    const role = new Select("recruit-bot-role", (value) => {
      draft.change(bot.id, { role: value as Role });
      showRole();
    });
    role.options = ROLES.map((value) => ({ value, label: text.roles[value] }));
    role.value = bot.role;
    pair.append(field(text.bot.role, role.button, role.element));
  }
  showRole();
  const done = button(words.done, "small", () => {
    open = undefined;
    drawBots();
    document.getElementById(`recruit-edit-${bot.id}`)?.focus();
  });
  const form = el("form", "", pair, may, field(words.why, why));
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    done.click();
  });
  if (!draft.shared) {
    form.append(takeModelField(undefined, (player) => draft.play(bot.id, player)));
    choosePlayer(bot);
  }
  form.append(done);
  // It has no height before it is in the page.
  requestAnimationFrame(() => fit(why));
  return el("li", "open", form);
}

/** `place` is what the input is a part of. */
function field(name: string, input: HTMLElement, place = input): HTMLElement {
  const label = el("label", "", name);
  label.htmlFor = input.id;
  return el("div", "field", label, place);
}

/** The only place where something is created. */
async function create(): Promise<void> {
  if (!draft.name.trim()) {
    complain(text.team.nameMissing);
    return teamName.focus();
  }
  if (draft.bots.length < 2) return complain(words.nobody);
  const incomplete = draft.incomplete();
  if (incomplete) {
    open = incomplete.id;
    drawBots();
    complain(text.bot.jobMissing);
    return document.getElementById("recruit-bot-why")?.focus();
  }
  try {
    // Something may have changed in the folder since the user has chosen it.
    if (folder && !(await agreeOn(folder))) return complain(words.noTrust);
    await invoke("found_team", { name: draft.name, bots: draft.hires(), folder });
    dialog.close();
  } catch (error) {
    const isFolder = typeof error === "string";
    complain(
      isFolder
        ? (text.folders.problems[error as FolderProblem] ?? text.folders.problems.failed)
        : describeProblem(error as WriterProblem, planner.engine),
    );
  }
}
