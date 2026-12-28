import { invoke } from "@tauri-apps/api/core";
import { botOf, nameOf as nameOfBot, showTalk, tell } from "./cast";
import { guard, leave, unsaved } from "./closing";
import { button, el, find } from "./dom";
import { hint } from "./hint";
import { icon } from "./icons";
import { describeTeam } from "./recruit";
import { link, tool } from "./rows";
import { Select } from "./select";
import { text } from "./text";
import type { Team, Update } from "./view";

const choice = new Select(
  "team-choice",
  (team) => void invoke("select_team", { team: Number(team) }),
  "team",
);
const add = find("add-team", HTMLButtonElement);
const change = find("change-team", HTMLButtonElement);
const elsewhere = find("elsewhere", HTMLButtonElement);
const dialog = find("team-dialog", HTMLDialogElement);

let current: Team | undefined;
let teams: Team[] = [];
let drawn = "";
/** Leads to where somebody works. */
let goThere = (): void => {};

/** The list of teams, and the dialog to create, rename and remove them. */
export function setUpTeams(): void {
  const label = find("team-label", HTMLLabelElement);
  label.textContent = text.team.label;
  label.after(choice.element);
  for (const [element, name, label] of [
    [add, "plus", text.team.add],
    [change, "edit", text.team.change],
  ] as const) {
    element.append(icon(name));
    element.setAttribute("aria-label", label);
    hint(element, label);
  }
  add.addEventListener("click", () => showDialog(undefined));
  change.addEventListener("click", () => showDialog(current));
  elsewhere.addEventListener("click", () => goThere());
}

function nameOf(team: Team): string {
  return team.name || text.team.first;
}

export function teamName(id: number): string {
  const team = teams.find((team) => team.id === id);
  return team ? nameOf(team) : text.team.gone;
}

/** Whether somebody works in another conversation of the shown team. */
export function isInOtherTalk({ phase, talk, place }: Update): boolean {
  return phase !== "ready" && talk !== place;
}

export function showTeams(update: Update): void {
  teams = update.teams;
  current = teams.find(({ id }) => id === update.team);
  showElsewhere(update);
  // Not every time, because the user may have just opened the list.
  const content = JSON.stringify([teams, update.team]);
  if (content === drawn) return;
  drawn = content;
  const options = teams.map((team) => {
    // The panel says it about the shown team anyway.
    const isShown = team.id === update.team;
    const work = team.waiting ? text.team.waiting : team.busy ? text.team.busy : "";
    return { value: String(team.id), label: nameOf(team) + (work && !isShown ? ` (${work})` : "") };
  });
  choice.options = options;
  choice.value = String(update.team);
  // A long name does not fit.
  hint(choice.button, current ? nameOf(current) : "");
}

/** Says who has to finish before the user can write here, or who needs the user. */
function showElsewhere(update: Update): void {
  const isHere = isInOtherTalk(update);
  // Whoever waits for a decision is more important than work in this tab.
  const other = update.blocked ?? update.needy;
  elsewhere.hidden = !other && !isHere;
  let news = "";
  let isWaiting = false;
  if (other) {
    isWaiting = other.waiting;
    const team = teams.find(({ id }) => id === other.team);
    const tab = other.name || text.tabs.empty;
    const name = team && team.id !== update.team ? `${nameOf(team)}: ${tab}` : tab;
    news = (isWaiting ? text.tabs.waitsElsewhere : text.tabs.worksElsewhere)(name);
    goThere = () => void tell("select_tab", { tab: other.tab });
  } else if (isHere) {
    const { place } = update;
    isWaiting = update.waiting;
    const name = place === null ? text.talk.team : nameOfBot(botOf(place));
    news = (isWaiting ? text.talk.waitsElsewhere : text.talk.worksElsewhere)(name);
    goThere = () => showTalk(place);
  }
  // Not every time, because the user may be pressing it.
  if (elsewhere.hidden || elsewhere.firstElementChild?.textContent === news) return;
  elsewhere.classList.toggle("waiting", isWaiting);
  elsewhere.replaceChildren(el("span", "", news), el("b", "", text.team.show));
}

function showDialog(team: Team | undefined): void {
  const title = el("h2", "", icon(team ? "edit" : "plus"), team ? text.team.change : text.team.add);
  title.id = "team-title";
  const name = el("input");
  name.id = "team-name";
  name.maxLength = 32;
  name.value = team?.name ?? "";
  name.placeholder = team ? text.team.first : "";
  const label = el("label", "", text.team.name);
  label.htmlFor = name.id;
  const problem = el("p", "problem");
  problem.id = "team-problem";
  problem.setAttribute("role", "alert");
  name.setAttribute("aria-describedby", problem.id);
  name.addEventListener("input", () => (problem.textContent = ""));
  const save = el("button", "primary", team ? text.save : text.team.create);
  // Another way to a team, which takes the name along.
  const describe = el("div", "group", link("describe-team", ...text.recruit.open, () => {
    dialog.close();
    void describeTeam(name.value.trim());
  }));
  const form = el(
    "form",
    "",
    title,
    el("p", "", team ? text.team.changeHelp : text.team.addHelp),
    el("div", "field", label, name),
    problem,
    ...(team ? [] : [describe]),
    el("div", "buttons", save, button(text.cancel, "", () => leave(dialog))),
  );
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    // The first team has a name even without one.
    if (!team && !name.value.trim()) {
      problem.textContent = text.team.nameMissing;
      name.focus();
      return;
    }
    if (team) void tell("rename_team", { name: name.value });
    else void invoke("create_team", { name: name.value });
    dialog.close();
  });
  if (team) {
    const remove = tool("trash", text.team.remove, () => confirmRemoval(team));
    remove.classList.add("end");
    remove.disabled = teams.length === 1 || team.busy;
    if (remove.disabled) hint(remove, team.busy ? text.team.isBusy : text.team.isLast);
    form.querySelector(".buttons")!.append(remove);
  }
  const before = name.value;
  guard(dialog, () => unsaved(name.value.trim() !== before));
  dialog.replaceChildren(form);
  if (!dialog.open) dialog.showModal();
  name.focus();
}

function confirmRemoval(team: Team): void {
  guard(dialog);
  const title = el("h2", "", icon("warning"), text.team.removeTitle(nameOf(team)));
  title.id = "team-title";
  const stay = button(text.cancel, "primary", () => dialog.close());
  const remove = button(text.team.remove, "danger", () => {
    void invoke("remove_team", { team: team.id });
    dialog.close();
  });
  dialog.replaceChildren(
    title,
    el("p", "", text.team.removeHelp),
    el("div", "buttons", stay, remove),
  );
  stay.focus();
}
