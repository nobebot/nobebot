import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

import { SMALL, type Look } from "../../assets/shapes";
import { BotAnimation, type BotState } from "../animation";
import { avatar, isSameLook } from "../figure";
import { describeBot, showBot } from "./bot";
import { botOf, nameOf, partner, showTalk } from "./cast";
import { button, el, find } from "./dom";
import { hint } from "./hint";
import { icon } from "./icons";
import { showLive } from "./live";
import { summary } from "./markdown";
import { text } from "./text";
import type { Bot, Count, Step, Talk, Update } from "./view";
import { showView } from "./views";

interface Member {
  bot: Bot;
  /** How it is drawn at the moment. What it does is shown by the eyes and by motion. */
  look: Look | undefined;
  row: HTMLElement;
  /** Opens the conversation with the bot. */
  open: HTMLButtonElement;
  settings: HTMLButtonElement;
  name: HTMLElement;
  chip: HTMLElement;
  line: HTMLElement;
  animation: BotAnimation;
}

find("no-steps", HTMLElement).textContent = text.noSteps;
const list = find("team", HTMLUListElement);
/** The conversation with everybody comes first. */
const teamStatus = el("span", "line");
const crowd = el("span", "portrait");
const teamOpen = button("", "open", () => go(null));
teamOpen.append(crowd, el("div", "", el("b", "", text.talk.team), teamStatus), newsMark());
const teamRow = el("li", "bot", teamOpen);
/** How many bots fit into the picture of the team. With more, the last place says how many. */
const CROWD = 4;
let members: Member[] = [];
/** By the tab, and then by the bot. */
type States = Partial<Record<number, Partial<Record<number, BotState>>>>;
let states: States = {};
let view: Update | undefined;

/** What the bot does in the shown tab. */
function stateOf(bot: number): BotState | undefined {
  return states[view?.tab ?? 0]?.[bot];
}

function go(talk: Talk): void {
  showTalk(talk);
  showView("chat");
}

export async function setUpTeam(): Promise<void> {
  // Listen first, so that no change is lost.
  await listen<States>("team-state", ({ payload }) => showStates(payload));
  showStates(await invoke<States>("team_state"));
}

/** Draws those who are new, and forgets those who are gone. */
function updateMembers(bots: Bot[]): void {
  const isSame = bots.length === members.length && bots.every((bot, i) => bot.id === members[i]!.bot.id);
  if (!isSame) {
    const before = members;
    members = bots.map((bot) => before.find((member) => member.bot.id === bot.id) ?? create(bot));
    const gone = before.filter((member) => !members.includes(member));
    for (const { animation } of gone) animation.stop();
    list.replaceChildren(teamRow, ...members.map(({ row }) => row));
  }
  if (!isSame || members.some(({ look }, index) => !isSameLook(look, bots[index]!))) {
    drawCrowd(bots);
  }
  members.forEach((member, index) => {
    member.bot = bots[index]!;
    if (!isSameLook(member.look, member.bot)) dress(member);
  });
}

/** The style sheet gives every number of bots its own arrangement. */
function drawCrowd(bots: Bot[]): void {
  const isCrowded = bots.length > CROWD;
  const shown = bots.slice(0, isCrowded ? CROWD - 1 : CROWD).map(avatar);
  crowd.replaceChildren(...shown);
  if (isCrowded) crowd.append(el("span", "more", `+${bots.length - shown.length}`));
  crowd.dataset.count = String(crowd.childElementCount);
}

function create(bot: Bot): Member {
  const portrait = el("canvas");
  portrait.setAttribute("aria-hidden", "true");
  const name = el("b");
  const chip = el("span", "chip");
  const line = el("span", "line");
  const open = button("", "open", () => go(bot.id));
  open.append(portrait, el("div", "", el("span", "top", name, chip), line), newsMark());
  const settings = button("", "square settings", () => showBot(member.bot));
  settings.append(icon("edit"));
  const row = el("li", "bot", open, settings);
  const member: Member = {
    bot,
    look: undefined,
    row,
    open,
    settings,
    name,
    chip,
    line,
    animation: new BotAnimation(portrait, bot, SMALL),
  };
  return member;
}

function dress(member: Member): void {
  member.look = member.bot;
  member.animation.wear(member.bot);
}

function showStates(update: States): void {
  states = update;
  if (view) showTeam(view);
}

export function showTeam(update: Update): void {
  view = update;
  // Measure first, because the list gets shorter when something above it grows.
  const steps = find("steps", HTMLElement);
  const isAtEnd = steps.scrollHeight - steps.scrollTop - steps.clientHeight < 20;
  updateMembers(update.bots);
  for (const member of members) {
    const { bot, row, open, settings, name, chip, line, animation } = member;
    const state = describeMember(bot, update);
    name.textContent = nameOf(bot);
    chip.textContent = state;
    chip.className = `chip ${toneOf(state)}`;
    line.textContent = describeLine(bot, update);
    hint(open, describeBot(bot));
    settings.setAttribute("aria-label", text.talk.settings(nameOf(bot)));
    hint(settings, text.talk.settings(nameOf(bot)));
    markRow(row, open, bot.id, update);
    animation.play(pose(bot, update));
  }
  markRow(teamRow, teamOpen, null, update);
  teamStatus.textContent = describeTeam(update);
  showStatus(update);
  showOrders(update);
  showLive(update, pose);
  steps.replaceChildren(...update.steps.map(drawStep));
  if (isAtEnd) steps.scrollTop = steps.scrollHeight;
}

/** A small square on somebody who has something for the user. */
function newsMark(): HTMLElement {
  const mark = el("i", "news");
  mark.setAttribute("role", "img");
  return mark;
}

/** Shows which conversation is open, and where the user is needed. */
function markRow(row: HTMLElement, open: HTMLElement, talk: Talk, update: Update): void {
  const isShown = talk === update.talk;
  row.classList.toggle("shown", isShown);
  if (isShown) open.setAttribute("aria-current", "true");
  else open.removeAttribute("aria-current");
  const isWorking = update.phase !== "ready" && talk === update.place;
  const isWaiting = isWorking && update.waiting;
  const isNew = update.news.includes(talk);
  row.classList.toggle("waiting", isWaiting);
  const mark = open.querySelector<HTMLElement>(".news")!;
  mark.hidden = !isWaiting && !isNew;
  mark.setAttribute("aria-label", isWaiting ? text.states.waiting : text.talk.news);
}

function describeTeam({ phase, place, waiting, news }: Update): string {
  if (phase !== "ready" && place === null) {
    return waiting ? text.states.waiting : text.talk.working;
  }
  return news.includes(null) ? text.talk.news : text.talk.everybody;
}

function isResult(state: BotState | undefined): state is "error" | "success" {
  return state === "error" || state === "success";
}

function pose({ id, role }: Bot, { phase, active, waiting }: Update): BotState {
  const state = stateOf(id) ?? "idle";
  if (phase !== "ready" && id === active) {
    if (waiting) return "waiting";
    // Do not sleep on the job.
    return state === "sleeping" || state === "waiting" ? "idle" : state;
  }
  if (isResult(state)) return state;
  if (role !== "boss") return "sleeping";
  return phase === "ready" && state === "sleeping" ? "sleeping" : "idle";
}

function describeMember({ id, role }: Bot, update: Update): string {
  if (update.phase !== "ready" && id === update.active) return describeWork(update);
  if (update.phase === "ready" && id === update.interrupted) return text.card.states.missing;
  const state = stateOf(id);
  if (isResult(state)) return text.states[state];
  if (role === "boss") {
    const isInvolved = update.phase !== "ready" && update.place === null;
    return isInvolved ? text.status.awaitsReport : text.states.idle;
  }
  return update.reported.includes(id) ? text.status.reported : text.status.resting;
}

/** The color of a state. Anything else is nothing special. */
function toneOf(state: string): string {
  const { states, status, card } = text;
  if (state === states.success || state === status.reported) return "good";
  if (state === states.error) return "bad";
  return state === states.waiting || state === card.states.missing ? "warn" : "";
}

/** What a bot does now, or has said in the end. */
function describeLine({ id }: Bot, update: Update): string {
  const { phase, active, waiting, steps, lines } = update;
  if (phase !== "ready" && id === active) {
    if (waiting) return text.status.waitingDetail;
    const step = steps.findLast((step) => step.status === "running" && step.bot === id);
    if (step) return describe(step);
  }
  return summary(lines[id] ?? "") || text.talk.nothing;
}

/** What the one whose turn it is does. */
function describeWork({ phase, active, waiting }: Update): string {
  if (waiting) return text.states.waiting;
  if (phase === "starting" || phase === "stopping") return text.status[phase];
  const state = stateOf(active) ?? "idle";
  const isThinking = state === "idle" || state === "sleeping" || state === "waiting";
  return isThinking ? text.status.thinking : text.states[state];
}

function showStatus(update: Update): void {
  const { phase, waiting, steps } = update;
  const active = phase === "ready" ? (partner()?.id ?? update.active) : update.active;
  const state = stateOf(active);
  let status: string;
  let detail = "";
  if (phase === "ready") {
    status = text.states[isResult(state) ? state : "idle"];
  } else {
    const work = describeWork(update);
    status = !waiting && isResult(state) ? work : text.doing(nameOf(botOf(active)), work);
    const running = steps.findLast((step) => step.status === "running");
    if (waiting) {
      detail = text.status.waitingDetail;
    } else if (running && phase === "working") {
      detail = work === text.status.thinking ? describe(running) : running.target;
    }
  }
  find("status", HTMLElement).textContent = status;
  find("status-detail", HTMLElement).textContent = detail;
}

function showOrders({ orders, fixes }: Update): void {
  const count = (label: string, help: string, { used, limit }: Count) => {
    const element = el("span", "", `${label} `, el("b", "", `${used}/${limit}`));
    hint(element, help);
    return element;
  };
  const line = find("orders", HTMLElement);
  line.hidden = orders.used === 0;
  line.replaceChildren(count(text.orders, text.ordersHelp, orders));
  if (fixes.used > 0) line.append(count(text.fixes, text.fixesHelp, fixes));
}

function describe({ kind, target }: Step): string {
  return `${text.steps[kind]} ${target}`.trim();
}

function drawStep(step: Step): HTMLElement {
  const label = el("span", "", describe(step));
  hint(label, step.target);
  const mark = el("span", "mark", icon(step.status === "running" ? step.kind : step.status));
  mark.setAttribute("role", "img");
  mark.setAttribute("aria-label", text.stepStatus[step.status]);
  hint(mark, text.stepStatus[step.status]);
  return el("li", step.status, mark, label, el("small", "", nameOf(botOf(step.bot))));
}
