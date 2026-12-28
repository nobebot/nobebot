import { invoke } from "@tauri-apps/api/core";
import { avatar } from "../figure";
import { nameOf } from "./cast";
import { button, el, find } from "./dom";
import { hint } from "./hint";
import { icon } from "./icons";
import { loadLibrary, searchSkills, shortCommit, sourceName } from "./library";
import { step } from "./popup";
import { remover, toggle } from "./rows";
import { shadeEdges } from "./shade";
import { addSkills, drawFacts, drawLicense, editSkill, updateSkill, type Way } from "./skill-dialog";
import { drawSkillFiles, problemText } from "./skill-files";
import { simplify, text } from "./text";
import type { Bot, Library, Skill, SkillText, SkillTeam, Update } from "./view";
import { currentView, onView } from "./views";

const page = find("skills", HTMLElement);
const query = el("input");
query.type = "search";
query.placeholder = text.skills.search;
query.setAttribute("aria-label", text.skills.search);
const add = button("", "primary", () => addSkills("own", arrived));
add.append(icon("plus"), el("span", "", text.skills.add));
const bar = el("div", "board-bar", el("div", "search", icon("search"), query), el("span", "space"), add);

const list = el("div", "skill-list");
list.setAttribute("aria-label", text.views.skills);
list.setAttribute("role", "group");
const nothing = el("p", "quiet", text.skills.nothingFound);
nothing.setAttribute("role", "status");
const side = el("div", "skill-side", list, nothing);
const sheet = el("div", "skill-sheet");
const problem = el("p", "problem");
problem.setAttribute("role", "alert");
const both = el("div", "skill-columns", side, el("div", "shade", sheet));

let library: Library = { skills: [], teams: [] };
let chosen: number | undefined;
/** What is on the screen, so that it is only drawn again if something is different. */
let drawn = "";
/** The bots, as the panel knows them. */
let cast = "";
/** Answers to older questions do not count any more. */
let request = 0;

export function setUpSkills(): void {
  page.append(bar, problem, both);
  query.addEventListener("input", draw);
  query.addEventListener("keydown", (event) => {
    if (event.key === "ArrowDown") {
      event.preventDefault();
      rows()[0]?.focus();
    } else if (event.key === "Escape" && query.value) {
      event.preventDefault();
      query.value = "";
      draw();
    }
  });
  list.addEventListener("keydown", (event) => {
    const all = rows();
    const at = all.indexOf(event.target as HTMLButtonElement);
    const next = step(event.key, at, all.length);
    if (next === undefined) return;
    event.preventDefault();
    all[next]?.click();
    // They are new after a click.
    rows()[next]?.focus();
  });
  shadeEdges(sheet);
  onView(look);
  window.addEventListener("focus", look);
  look();
}

function rows(): HTMLButtonElement[] {
  return [...list.querySelectorAll("button")];
}

/** Somebody may have changed the bots. */
export function showSkills({ team, teams, bots }: Update): void {
  const now = JSON.stringify([team, teams.map(({ id, name }) => [id, name]), bots]);
  if (now === cast) return;
  cast = now;
  look();
}

function look(): void {
  if (currentView() === "skills") void load();
}

async function load(): Promise<void> {
  const id = ++request;
  try {
    const loaded = await loadLibrary();
    if (id !== request) return;
    library = loaded;
    problem.textContent = "";
    draw();
  } catch (error) {
    if (id === request) problem.textContent = problemText(error);
  }
}

/** The user has added something, or changed it. */
function arrived([first]: number[]): void {
  chosen = first;
  query.value = "";
  void load().then(() => rows().find((row) => row.matches("[aria-current]"))?.focus());
}

function draw(): void {
  const { skills } = library;
  const shown = searchSkills(skills, query.value, simplify, ({ source }) => sourceName(source, text.skills.source.own));
  if (!shown.some(({ id }) => id === chosen)) chosen = shown[0]?.id;
  page.classList.toggle("empty", skills.length === 0);
  const now = JSON.stringify([library, shown.map(({ id }) => id), chosen]);
  if (now === drawn) return;
  drawn = now;
  if (skills.length === 0) {
    both.replaceChildren(drawWelcome());
    return;
  }
  if (!side.isConnected) both.replaceChildren(side, sheet.parentElement!);
  nothing.hidden = shown.length > 0;
  const isInList = list.contains(document.activeElement);
  list.replaceChildren(...shown.map(drawRow));
  if (isInList) rows().find((row) => row.matches("[aria-current]"))?.focus();
  const skill = shown.find(({ id }) => id === chosen);
  if (skill) drawSkill(skill);
  else forget();
}

/** The ways to begin. */
function drawWelcome(): HTMLElement {
  const ways: [Way, "write" | "folder" | "fetch"][] = [["own", "write"], ["folder", "folder"], ["link", "fetch"]];
  const buttons = ways.map(([way, mark]) => {
    const element = button("", "", () => addSkills(way, arrived));
    element.append(icon(mark), text.skills.ways[way]);
    return element;
  });
  return el("div", "skill-welcome", el("h3", "", text.skills.welcome), el("p", "", text.skills.welcomeHelp), el("div", "buttons", ...buttons));
}

/** Every bot, with its team. */
function everybody(): [Bot, SkillTeam][] {
  return library.teams.flatMap((team) => team.bots.map((bot): [Bot, SkillTeam] => [bot, team]));
}

function usersOf(skill: Skill): Bot[] {
  const ids = new Set(skill.bots.map(({ bot }) => bot));
  return everybody().map(([bot]) => bot).filter(({ id }) => ids.has(id));
}

function drawRow(skill: Skill): HTMLElement {
  const isChosen = skill.id === chosen;
  const row = button("", "skill", () => {
    chosen = skill.id;
    draw();
  });
  const users = usersOf(skill);
  const names = users.map(nameOf).join(", ") || text.skills.nobody;
  const cast = el("span", "users", ...users.slice(0, 5).map(avatar), ...(users.length > 5 ? [`+${users.length - 5}`] : []));
  cast.setAttribute("role", "img");
  cast.setAttribute("aria-label", names);
  hint(cast, names);
  const source = el("span", "source", sourceName(skill.source, text.skills.source.own));
  const name = el("b", "", skill.name);
  if (skill.is_changed) name.append(icon("warning"));
  row.append(name, el("span", "about", skill.description), el("span", "foot", source, ...(users.length > 0 ? [cast] : [])));
  row.tabIndex = isChosen ? 0 : -1;
  if (isChosen) row.setAttribute("aria-current", "true");
  return row;
}

/** The parts of the skill that is shown. They stay, so that open files stay open. */
let head = "";
const top = el("div", "skill-head");
const users = el("section", "skill-part");
const files = el("section", "skill-part");

function forget(): void {
  head = "";
  sheet.replaceChildren();
}

function drawSkill(skill: Skill): void {
  const { bots, ...rest } = skill;
  const now = JSON.stringify(rest);
  drawUsers(skill);
  if (now === head) return;
  const isOther = !head || (JSON.parse(head) as Skill).id !== skill.id;
  head = now;
  drawHead(skill);
  const read = (path: string) => invoke<SkillText>("read_skill", { id: skill.id, path });
  const edit = skill.is_changed ? undefined : (path: string) => void editSkill(skill, path, arrived);
  files.replaceChildren(el("h4", "", text.skills.files), drawSkillFiles(skill.files, read, edit), ...drawLicense(skill.license));
  sheet.replaceChildren(top, users, files);
  if (isOther) sheet.scrollTop = 0;
}

function drawHead(skill: Skill): void {
  const { source } = skill;
  const tools = el("div", "skill-tools");
  if (source.kind !== "own") {
    const update = button("", "small", () => void updateSkill(skill, arrived));
    update.append(icon("again"), text.skills.lookForUpdate);
    update.disabled = skill.is_changed;
    tools.append(update);
  }
  const [removal] = remover(text.skills.remove, skill.name, text.skills.removeHelp, () => {
    chosen = undefined;
    void invoke("remove_skill", { id: skill.id }).then(load, complain);
  });
  tools.append(removal);
  const path = source.kind === "github" ? source.path : "";
  top.replaceChildren(
    el("div", "top", el("h3", "", skill.name), tools),
    el("p", "", skill.description),
    ...(skill.is_changed ? [drawChanged(skill)] : []),
    ...(source.kind === "own" ? [] : [drawFacts(source, path, skill.license)]),
    ...(skill.is_edited ? [el("p", "quiet", source.kind === "github" ? text.skills.editedSince(shortCommit(source.commit)) : text.skills.edited)] : []),
  );
}

/** Nobody gets the skill until the user has looked at it. */
function drawChanged(skill: Skill): HTMLElement {
  const agree = button(text.skills.accept, "small", () => {
    void invoke("accept_skill", { id: skill.id, files: skill.files }).then(load, complain);
  });
  return el("div", "changed-note", icon("warning"), el("p", "", text.skills.changed), agree);
}

function complain(error: unknown): void {
  problem.textContent = problemText(error);
  // Whatever it was, the list may be older than the files.
  drawn = "";
  const words = problem.textContent;
  void load().then(() => (problem.textContent = words));
}

function drawUsers(skill: Skill): void {
  const focused = document.activeElement?.id;
  const hasTeams = library.teams.length > 1;
  const groups = library.teams.map((team) => {
    const switches = team.bots.map((bot) => drawUser(skill, bot));
    const box = el("div", "group", ...switches);
    return hasTeams ? el("div", "with-title", el("h5", "", team.name || text.team.first), box) : box;
  });
  const hasAntigravity = everybody().some(([bot]) => bot.engine === "antigravity");
  users.replaceChildren(el("h4", "", text.skills.bots), ...groups, ...(hasAntigravity ? [el("p", "quiet", text.skills.antigravity)] : []));
  if (focused?.startsWith("skill-bot-")) document.getElementById(focused)?.focus();
}

function drawUser(skill: Skill, bot: Bot): HTMLElement {
  const user = skill.bots.find((user) => user.bot === bot.id);
  const input = toggle(`skill-bot-${bot.id}`, user !== undefined, (isOn) => {
    void invoke("assign_skill", { id: skill.id, bot: bot.id, isOn }).then(load, complain);
  });
  const label = el("label", "", nameOf(bot));
  label.htmlFor = input.id;
  const note = user && !skill.is_changed && user.reach !== "files" ? text.skills.reach[user.reach] : "";
  const about = el("p", note && user?.reach === "nothing" ? "warn" : "", note || `${text.roles[bot.role]} · ${text.engines[bot.engine]}`);
  about.id = `${input.id}-help`;
  input.setAttribute("aria-describedby", about.id);
  return el("div", "setting user", avatar(bot), el("div", "", label, about), input);
}
