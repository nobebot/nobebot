import { invoke } from "@tauri-apps/api/core";
import { text } from "./text";
import type { Bot, Player, Role, Talk, Update } from "./view";

/** Who is in the team that the panel shows. */
let view: Pick<Update, "team" | "teams" | "tab" | "bots" | "former" | "talk" | "shelved" | "swap"> = {
  team: 0,
  teams: [],
  tab: 0,
  bots: [],
  former: [],
  talk: null,
  shelved: 0,
  swap: null,
};
/** Whoever shows something that depends on who is working. */
const followers = new Map<HTMLElement, () => void>();


export function setCast(update: Update): void {
  view = update;
  for (const [owner, act] of followers) {
    if (owner.isConnected) act();
    else followers.delete(owner);
  }
}

/** Whether a bot is working, in whatever team and tab. */
export function isAnybodyBusy(): boolean {
  return view.teams.some(({ busy }) => busy);
}

/** Calls it now, and whenever that may have changed, as long as `owner` is in the page. */
export function followBusy(owner: HTMLElement, act: () => void): void {
  followers.set(owner, act);
  act();
}

/** How many tabs of the last time are not open. */
export function closedTabs(): number {
  return view.shelved;
}

/** Calls a command that is about the shown tab, or its team. */
export function tell<T = void>(command: string, args: Record<string, unknown> = {}): Promise<T> {
  return invoke<T>(command, { team: view.team, tab: view.tab, ...args });
}

/** The bot that the user talks to alone. */
export function partner(): Bot | undefined {
  return view.talk === null ? undefined : botOf(view.talk);
}

export function showTalk(talk: Talk): void {
  if (talk !== view.talk) void tell("show_talk", { talk });
}

export function bots(): Bot[] {
  return view.bots;
}

/** Also finds those who are gone. */
export function botOf(id: number): Bot {
  const bot = [...view.bots, ...view.former].find((bot) => bot.id === id);
  if (!bot) throw new Error(`Unknown bot ${id}`);
  return bot;
}

/** What a bot works with in this tab, which may be about a card with a model of its own. */
export function playerOf({ id, engine, model, effort }: Bot): Player {
  const [swapped, player] = view.swap ?? [];
  return player && swapped === id ? player : { engine, model, effort };
}

/** The team that the panel shows, and the names of the others. */
export function currentTeam(): number {
  return view.team;
}

export function teamName(id: number): string {
  return view.teams.find((team) => team.id === id)?.name || text.team.first;
}

export function nameOf(bot: Bot): string {
  return bot.name || defaultName(bot.role);
}

/** For bots that the user has not given a name. */
export function defaultName(role: Role): string {
  return role === "custom" ? text.bot.customName : text.roles[role];
}
