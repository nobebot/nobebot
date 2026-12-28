import { COLORS, LARGE } from "../../assets/shapes";
import { BotAnimation } from "../animation";
import { SkillField } from "./bot-skills";
import { bots, defaultName, nameOf, playerOf, tell } from "./cast";
import { newLook } from "../new-look";
import { guard, leave, unsaved } from "./closing";
import { button, el, find, fit } from "./dom";
import { hint } from "./hint";
import { icon } from "./icons";
import { LookField, shapes } from "./look";
import { chosenPlayer, choosePlayer, forgetModels, takeModelField } from "./models";
import { settings } from "./own";
import { remover } from "./rows";
import { Select } from "./select";
import { text } from "./text";
import type { Bot, Engine, Permissions, Role, Update } from "./view";
import { RoleWriter } from "./writer";

/** The boss is not one of them, because every team has exactly one. */
const roles: Role[] = ["builder", "tester", "reviewer", "designer", "custom"];
const switches = ["read", "edit", "run"] as const;
/** Must match `MAX_JOB` in src-tauri/src/team.rs. */
const MAX_JOB = 2000;

const add = find("add-bot", HTMLButtonElement);
const dialog = find("bot-dialog", HTMLDialogElement);
/** Only for screen readers, because the picture and the fields say it. */
const title = el("h2", "hidden");
title.id = "bot-title";
const name = el("input");
name.id = "bot-name";
name.maxLength = 32;
const role = new Select("bot-role", showRole);
role.options = roles.map((value) => ({ value, label: text.roles[value] }));
const about = el("p", "about");
const job = el("textarea");
job.id = "bot-job";
job.rows = 2;
job.maxLength = MAX_JOB;
job.placeholder = text.bot.jobExample;
const jobProblem = el("p", "problem");
jobProblem.id = "bot-job-problem";
jobProblem.setAttribute("role", "alert");
job.setAttribute("aria-describedby", `${jobProblem.id} ${job.id}-status`);
const writer = new RoleWriter(job, read);
const memory = el("p", "quiet", text.bot.memory);
const busy = el("p", "quiet", text.bot.busy);
const save = el("button", "primary", text.save);
const [removal, remove] = remover(text.settings.folders.remove, text.bot.remove, text.bot.remove, () => {
  void tell("remove_bot", { bot: bot.id });
  dialog.close();
});
removal.classList.add("end");

const roleField = field(text.bot.role, role.button, role.element);
const lookField = new LookField("bot", showLook);
/** The bot as it will look, big and moving. */
const stage = el("div", "stage");
let preview: BotAnimation | undefined;

const jobLabel = el("label", "", text.bot.job);
jobLabel.htmlFor = job.id;
job.addEventListener("input", () => {
  jobProblem.textContent = "";
  fit(job);
});
const skills = new SkillField();
const [mayField, maySwitches] = drawSwitches();
/** What is different with the chosen engine. */
const engineNote = el("p", "privacy", text.bot.codexNote);
const jobField = el("div", "field", el("div", "with-tools", jobLabel, writer.element), job, writer.status, jobProblem);

/** Everything but the buttons, which stay below it. */
const sheet = el(
  "div",
  "sheet",
  stage,
  title,
  lookField.element,
  el("div", "pair", field(text.bot.name, name), roleField),
  about,
  mayField,
  jobField,
  skills.element,
  memory,
  busy,
);
const buttons = el("div", "buttons", save, button(text.cancel, "", () => leave(dialog)), removal);
const form = el("form", "", sheet, buttons);
form.addEventListener("submit", (event) => {
  event.preventDefault();
  if (chosenRole() === "custom" && !job.value.trim()) {
    jobProblem.textContent = text.bot.jobMissing;
    job.focus();
    jobField.scrollIntoView({ block: "nearest" });
    return;
  }
  // A new one has no number yet, so the app gives it the skills.
  if (isNew) void tell("add_bot", { bot: read(), skills: skills.value });
  else {
    void tell("change_bot", { bot: read() });
    void skills.save(bot.id);
  }
  dialog.close();
});
dialog.append(form);
dialog.addEventListener("close", () => {
  preview?.stop();
  writer.reset();
  forgetModels();
});

const nothing: Permissions = { read: false, edit: false, run: false };
let bot: Bot;
let isNew = false;
/** What was in the form before the user has changed something. */
let before = "";

guard(dialog, () => unsaved(readForm() !== before || skills.isChanged));

add.append(icon("plus"), el("span", "", text.bot.add));
add.addEventListener("click", () => {
  const look = newLook(bots(), { shapes, colors: COLORS });
  show({ id: 0, role: "builder", name: "", ...look, ...settings.new_bot, job: "", may: nothing }, true);
});

function drawSwitches(): [HTMLElement, Record<keyof Permissions, HTMLInputElement>] {
  const group = el("div", "choices");
  group.setAttribute("role", "group");
  group.setAttribute("aria-label", text.bot.may);
  const [read, edit, run] = switches.map((name) => {
    const input = el("input");
    input.type = "checkbox";
    input.setAttribute("role", "switch");
    const [label, help] = text.bot.switches[name];
    group.append(el("label", "choice", input, el("span", "", el("b", "", label), help)));
    return input;
  }) as [HTMLInputElement, HTMLInputElement, HTMLInputElement];
  // Nobody can change a file without seeing it.
  edit.addEventListener("change", () => (read.checked ||= edit.checked));
  read.addEventListener("change", () => (edit.checked &&= read.checked));
  group.addEventListener("change", explainSkills);
  return [group, { read, edit, run }];
}

/** `place` is what the input is a part of. */
function field(label: string, input: HTMLElement, place = input): HTMLElement {
  const element = el("label", "", label);
  element.htmlFor = input.id;
  return el("div", "field", element, place);
}

/** Without the model, which may only get its name a bit later. */
function readForm(): string {
  const may = switches.map((name) => maySwitches[name].checked);
  return JSON.stringify([name.value.trim(), job.value.trim(), chosenRole(), lookField.value, may]);
}

/** What the user has entered. */
function read(): Bot {
  const isCustom = chosenRole() === "custom";
  const { read, edit, run } = maySwitches;
  const chosen: Bot = {
    id: bot.id,
    role: chosenRole(),
    name: name.value.trim(),
    ...lookField.value,
    ...chosenPlayer(),
    job: job.value.trim(),
    may: isCustom ? { read: read.checked, edit: edit.checked, run: run.checked } : nothing,
  };
  // Two bots with the same name would be hard to tell apart.
  const others = bots().filter(({ id }) => isNew || id !== bot.id);
  const isTaken = (name: string) => others.some((other) => nameOf(other) === name);
  if (!chosen.name && isTaken(nameOf(chosen))) {
    let number = 2;
    while (isTaken(`${defaultName(chosen.role)} ${number}`)) number += 1;
    chosen.name = `${defaultName(chosen.role)} ${number}`;
  }
  return chosen;
}

function chosenRole(): Role {
  return bot.role === "boss" ? "boss" : (role.value as Role);
}

/** For the tooltip. */
export function describeBot(bot: Bot): string {
  const { engine, model } = playerOf(bot);
  const player = model ? `${text.engines[engine]}, ${model}` : text.engines[engine];
  return `${text.roles[bot.role]}, ${player}`;
}

export function updateBots(update: Update): void {
  // They work in all tabs of the team.
  const isBusy = update.teams.some((team) => team.id === update.team && team.busy);
  add.disabled = isBusy;
  hint(add, isBusy ? text.bot.busy : "");
  save.disabled = isBusy;
  remove.disabled = isBusy;
  busy.hidden = !isBusy;
}

export function showBot(chosen: Bot): void {
  show(chosen, false);
}

function show(chosen: Bot, isNewBot: boolean): void {
  bot = chosen;
  isNew = isNewBot;
  const isBoss = bot.role === "boss";
  title.textContent = isNew ? text.bot.add : nameOf(bot);
  roleField.hidden = isBoss;
  if (!isBoss) role.value = bot.role;
  name.value = bot.name;
  job.value = bot.job;
  jobProblem.textContent = "";
  // A new role starts with as little as possible.
  const may = bot.role === "custom" ? bot.may : { ...nothing, read: true };
  for (const name of switches) maySwitches[name].checked = may[name];
  lookField.value = bot;
  showLook();
  removal.hidden = isNew || isBoss;
  memory.hidden = isNew;
  save.textContent = isNew ? text.bot.create : text.save;
  showRole();
  jobField.after(takeModelField(undefined, ({ engine }) => showEngine(engine)), engineNote);
  choosePlayer(bot);
  writer.reset();
  showEngine(bot.engine);
  before = readForm();
  void skills.show(isNew ? undefined : bot.id);
  dialog.showModal();
  fit(job);
  sheet.scrollTop = 0;
  name.focus();
}

/** How much of its skills the bot will get. */
function explainSkills(): void {
  const { read, edit, run } = maySwitches;
  const may = { read: read.checked, edit: edit.checked, run: run.checked };
  skills.explain({ engine: chosenPlayer().engine, role: chosenRole(), may });
}

function showEngine(engine: Engine): void {
  explainSkills();
  writer.setEngine(engine);
  engineNote.hidden = engine !== "codex";
}

function showLook(): void {
  const look = lookField.value;
  const canvas = el("canvas");
  canvas.setAttribute("role", "img");
  canvas.setAttribute("aria-label", `${text.shapes[look.shape]}, ${text.colors[look.color]}`);
  stage.replaceChildren(canvas);
  preview?.stop();
  preview = new BotAnimation(canvas, look, LARGE);
  preview.play("idle");
}

function showRole(): void {
  const chosen = chosenRole();
  about.textContent = text.bot.permissions[chosen];
  mayField.hidden = chosen !== "custom";
  jobProblem.textContent = "";
  name.placeholder = defaultName(chosen);
  explainSkills();
}
