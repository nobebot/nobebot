import { tell } from "./cast";
import { find } from "./dom";
import { recall, remember } from "./own";
import { segments } from "./rows";
import { Select } from "./select";
import { teamName } from "./teams";
import { text } from "./text";
import type { Update } from "./view";
import { currentView, onView, stayDuring } from "./views";

/**
 * Whose cards and changes the user sees in the folder, next to its name. The bots on the
 * left are only there in the chat, so this is also the way to another team.
 */
const SCOPES = ["team", "all"] as const;
type Scope = (typeof SCOPES)[number];

const box = find("whose", HTMLElement);
const followers: (() => void)[] = [];
let scope: Scope = SCOPES.find((name) => name === recall("scope")) ?? "all";
let hasOthers = false;
let drawn = "";

const choice = new Select(
  "team-here",
  (team) => void stayDuring(tell("select_team_here", { choice: Number(team) })),
  "team",
);
choice.button.setAttribute("aria-label", text.team.label);

const scopes = segments(text.whose.label, { team: text.whose.team, all: text.whose.all }, scope, (name) => {
  scope = name;
  remember("scope", name);
  for (const act of followers) act();
});

export function setUpWhose(): void {
  box.append(choice.element, scopes.element);
  onView(draw);
  draw();
}

/** Whether there is somebody to tell apart. */
export function hasOtherTeams(): boolean {
  return hasOthers;
}

export function isOnlyTeam(): boolean {
  return hasOthers && scope === "team";
}

/** Calls it whenever the user wants to see less or more. */
export function onWhose(act: () => void): void {
  followers.push(act);
}

/** Before anything that depends on it. */
export function showWhose({ teams, team }: Update): void {
  hasOthers = teams.length > 1;
  // Not every time, because the user may have just opened the list.
  const now = JSON.stringify([teams.map(({ id, name }) => [id, name]), team]);
  if (now !== drawn) {
    drawn = now;
    choice.options = teams.map(({ id }) => ({ value: String(id), label: teamName(id) }));
    choice.value = String(team);
  }
  draw();
}

function draw(): void {
  box.hidden = !hasOthers || currentView() === "chat";
}
