import { tell } from "./cast";
import { button, el } from "./dom";
import { hint } from "./hint";
import { icon, logo } from "./icons";
import { logoOf } from "./logos";
import { Popup, step } from "./popup";
import {
  checkProviders,
  configureProviders,
  describeState,
  isUsable as isProviderUsable,
  markOf,
  nameOfProvider,
  PROVIDERS,
  stateOf,
} from "./providers";
import { Select } from "./select";
import { text } from "./text";
import type { Catalog, Engine, Model, Player } from "./view";

/** If there is less room next to the button, the list covers it. */
const LEAST = 340;

/** What every engine offers, as far as it has told. */
const known = new Map<Engine, Catalog>();
/** The engines that are being asked, and those that gave no answer. */
const asked = new Set<Engine>();
const failed = new Set<Engine>();

let player: Player = { engine: "opencode", model: null, effort: null };
/** Whose models are in the list. */
let shown: Engine = "opencode";
/** The rows of the list, and the one that the user has reached. */
let rows: { element: HTMLElement; model: string | null }[] = [];
let active = -1;

/** Wants to know at once what the user chooses. */
let follow: ((player: Player) => void) | undefined;
/** Why an engine cannot do what the field is for. Empty if it can. */
type Limit = (engine: Engine) => string;
let limit: Limit | undefined;
/** Whoever shows names of models outside of the field. */
let watcher: (() => void) | undefined;

const summary = el("span", "summary");
const label = el("span", "label");
const modelButton = el("button", "", label, summary, icon("down"));
modelButton.type = "button";
modelButton.id = "bot-model";
modelButton.setAttribute("aria-haspopup", "dialog");
modelButton.setAttribute("aria-expanded", "false");
/** Why the bot could not work with this. */
const problem = el("p", "problem");
problem.setAttribute("role", "status");
/** Read before the first message goes there. */
const privacy = el("p", "privacy");
privacy.id = "bot-privacy";

const rail = el("div", "rail");
rail.setAttribute("role", "tablist");
rail.setAttribute("aria-orientation", "vertical");
rail.setAttribute("aria-label", text.providers.title);
const tabs = PROVIDERS.map((provider) => {
  const tab = button("", "", () => turnTo(provider));
  tab.append(markOf(provider));
  tab.id = `provider-${provider}`;
  tab.setAttribute("role", "tab");
  tab.setAttribute("aria-controls", "models-page");
  tab.setAttribute("aria-label", text.providers.names[provider]);
  hint(tab, text.providers.names[provider]);
  return tab;
});
rail.append(...tabs);

const search = el("input");
search.id = "model-search";
search.placeholder = text.bot.search;
search.autocomplete = "off";
search.spellcheck = false;
search.setAttribute("aria-label", text.bot.search);
search.setAttribute("role", "combobox");
search.setAttribute("aria-expanded", "true");
search.setAttribute("aria-controls", "model-list");
search.setAttribute("aria-autocomplete", "list");
const list = el("div", "list");
list.id = "model-list";
list.tabIndex = -1;
list.setAttribute("role", "listbox");
list.setAttribute("aria-label", text.bot.model);
const status = el("p", "status");
status.setAttribute("role", "status");

const effort = new Select("bot-effort", (value) => {
  player = { ...player, effort: value || null };
  drawSummary();
  follow?.(player);
});
const effortLabel = el("label", "", text.bot.effort);
effortLabel.htmlFor = effort.button.id;
const effortField = el("div", "effort", effortLabel, effort.element);

const page = el("div", "page");
page.id = "models-page";
page.setAttribute("role", "tabpanel");
const box = el("div", "models", rail, page);
box.popover = "manual";
box.setAttribute("role", "dialog");
box.setAttribute("aria-label", text.bot.model);
const modelField = el("div", "model", modelButton, box, problem, privacy);

const popup = new Popup(box, () => modelButton.setAttribute("aria-expanded", "false"));

modelButton.addEventListener("click", () => (popup.isOpen ? popup.close() : open()));
modelButton.addEventListener("keydown", (event) => {
  if (popup.isOpen || !["ArrowDown", "ArrowUp"].includes(event.key)) return;
  event.preventDefault();
  open();
});
box.addEventListener("keydown", (event) => {
  // Not when it was for the list of efforts.
  if (event.key !== "Escape" || event.defaultPrevented) return;
  event.preventDefault();
  popup.close();
  modelButton.focus();
});
box.addEventListener("focusout", ({ relatedTarget }) => {
  if (relatedTarget instanceof Node && !modelField.contains(relatedTarget)) popup.close();
});
rail.addEventListener("keydown", (event) => {
  const next = step(event.key, PROVIDERS.indexOf(shown), PROVIDERS.length);
  if (next === undefined) return;
  event.preventDefault();
  turnTo(PROVIDERS[next]!);
  tabs[next]!.focus();
});
search.addEventListener("input", () => drawList());
search.addEventListener("keydown", (event) => {
  // It is a part of the form, but does not send it.
  if (event.key === "Enter") {
    event.preventDefault();
    const row = rows[active];
    if (row) pick(row.model);
  }
  const isInText = ["Home", "End"].includes(event.key);
  const next = isInText ? undefined : step(event.key, active, rows.length);
  if (next === undefined) return;
  event.preventDefault();
  reach(next, true);
});
list.addEventListener("click", ({ target }) => {
  const row = rows.find(({ element }) => target instanceof Node && element.contains(target));
  if (!row) return;
  pick(row.model);
  search.focus();
});
list.addEventListener("pointermove", ({ target }) => {
  const index = rows.findIndex(({ element }) => target instanceof Node && element.contains(target));
  if (index >= 0) reach(index, false);
});

/** There is only one, so it moves to whoever needs it. */
export function takeModelField(name = text.bot.model, act?: (player: Player) => void, whyNot?: Limit): HTMLElement {
  popup.close();
  label.textContent = name;
  follow = act;
  limit = whyNot;
  return modelField;
}

/** Calls it whenever an engine has said what it offers, or has not. */
export function watchModels(act: (() => void) | undefined): void {
  watcher = act;
}

/** What people call it, as far as that is known. Asks the engine if nobody has. */
export function nameOfPlayer(player: Player): string {
  const { engine, model } = player;
  if (!failed.has(engine)) void load(engine);
  const engineName = text.engines[engine];
  return `${modelOf(player)?.name ?? model ?? text.bot.standardModel} (${engineName})`;
}

/** What the user has chosen. */
export function chosenPlayer(): Player {
  return player;
}

export function choosePlayer({ engine, model, effort }: Player): void {
  popup.close();
  player = { engine, model, effort };
  drawSummary();
  void checkProviders().then(refresh);
}

/** Draws what may have changed, and asks for what is missing. */
function refresh(): void {
  drawSummary();
  void load(player.engine);
  if (popup.isOpen) turnTo(shown);
}

/** For those who come only for this. */
export function openModels(): void {
  if (!popup.isOpen) open();
}

function open(provider: Engine = player.engine): void {
  modelButton.focus();
  modelButton.scrollIntoView({ block: "nearest" });
  search.value = "";
  turnTo(provider);
  box.style.width = `${modelButton.offsetWidth}px`;
  popup.open(modelButton.getBoundingClientRect(), modelButton, LEAST);
  modelButton.setAttribute("aria-expanded", "true");
  if (search.isConnected) search.focus();
  else tabs[PROVIDERS.indexOf(shown)]!.focus();
  reach(active, true);
}

function turnTo(provider: Engine): void {
  if (provider !== shown) search.value = "";
  shown = provider;
  PROVIDERS.forEach((value, index) => {
    const tab = tabs[index]!;
    tab.setAttribute("aria-selected", String(value === shown));
    tab.tabIndex = value === shown ? 0 : -1;
    const isLimited = !!limit?.(value);
    tab.classList.toggle("unusable", isLimited || !isProviderUsable(value));
  });
  page.setAttribute("aria-labelledby", `provider-${shown}`);
  const reason = limit?.(shown) ?? "";
  const isUsable = !reason && isProviderUsable(shown);
  const about = text.bot.about[shown];
  const title = el("div", "title", nameOfProvider(shown), el("p", "", isUsable ? about : reason || describeState(shown)));
  page.classList.toggle("unusable", !isUsable);
  if (isUsable) {
    page.replaceChildren(title, search, list, status, effortField);
    drawList();
    void load(shown);
  } else {
    page.replaceChildren(title);
    if (!reason) page.append(button(text.providers.configure, "", () => void configure()));
  }
}

async function configure(): Promise<void> {
  const provider = shown;
  popup.close();
  await configureProviders();
  refresh();
  open(provider);
}

/** Asks again when the last answer was none, because the user may have just signed in. */
async function load(engine: Engine): Promise<void> {
  if (known.has(engine) || asked.has(engine) || stateOf(engine) !== "ready") return;
  asked.add(engine);
  failed.delete(engine);
  drawLoaded(engine);
  try {
    known.set(engine, await tell<Catalog>("catalog", { engine }));
  } catch {
    failed.add(engine);
  }
  asked.delete(engine);
  drawLoaded(engine);
}

/** The next window asks the engines again. */
export function forgetModels(): void {
  popup.close();
  known.clear();
  failed.clear();
}

function drawLoaded(engine: Engine): void {
  if (engine === player.engine) drawSummary();
  if (popup.isOpen && engine === shown) drawList();
  if (!asked.has(engine)) watcher?.();
}

/** The model that the bot would use, as far as that is known. */
function current(): Model | undefined {
  return modelOf(player);
}

function modelOf(player: Player): Model | undefined {
  const catalog = known.get(player.engine);
  const id = player.model ?? catalog?.default;
  return catalog?.models.find((model) => model.id === id);
}

function nameOfEffort({ id, name }: { id: string; name: string }): string {
  return text.bot.efforts[id] ?? name;
}

export function markOfModel(model: { id: string; name: string }, engine: Engine): Element {
  // It has only those of its maker, and their names do not say so.
  const mark = engine === "claude" ? "claude" : logoOf(model);
  // Not that of whoever offers it, because somebody else has made it.
  return mark ? logo(mark) : el("span", "letter", (model.name[0] ?? "?").toUpperCase());
}

function drawSummary(): void {
  const { engine, model } = player;
  const used = current();
  const chosen = used?.efforts.find(({ id }) => id === player.effort);
  const name = used?.name ?? model ?? text.bot.standardModel;
  const parts = [text.engines[engine]];
  if (chosen) parts.push(nameOfEffort(chosen));
  const mark = used || model ? markOfModel(used ?? { id: name, name }, engine) : markOf(engine);
  summary.replaceChildren(mark, el("b", "", name), el("span", "", parts.join(" · ")));
  problem.textContent =
    limit?.(engine) || (!isProviderUsable(engine) ? describeState(engine) : failed.has(engine) ? text.bot.noModels[engine] : "");
  privacy.textContent = text.bot.privacy[engine];
  privacy.hidden = !privacy.textContent;
  if (privacy.hidden) modelButton.removeAttribute("aria-describedby");
  else modelButton.setAttribute("aria-describedby", privacy.id);
  drawEffort();
}

function drawEffort(): void {
  const efforts = current()?.efforts ?? [];
  effortField.hidden = efforts.length === 0 || shown !== player.engine;
  effort.options = [
    { value: "", label: text.bot.standard },
    ...efforts.map((effort) => ({ value: effort.id, label: nameOfEffort(effort) })),
  ];
  effort.value = efforts.some(({ id }) => id === player.effort) ? player.effort! : "";
}

function drawList(): void {
  const engine = shown;
  const catalog = known.get(engine);
  const isPlaying = engine === player.engine;
  const words = search.value.toLowerCase().split(/\s+/).filter(Boolean);
  const models = catalog?.models ?? [];
  const found = models.filter(({ id, name, vendor }) => {
    const all = `${vendor} ${name} ${id}`.toLowerCase();
    return words.every((word) => all.includes(word));
  });
  const hasDefault = models.some(({ id }) => id === catalog?.default);
  const hasVendors = new Set(models.map(({ vendor }) => vendor)).size > 1;
  rows = found.map((model) => {
    // Then it stays the default when the user chooses another one there.
    const isDefault = model.id === catalog?.default;
    return { element: drawRow(hasVendors ? model : { ...model, vendor: "" }, isDefault, engine), model: isDefault ? null : model.id };
  });
  if (catalog && !hasDefault && words.length === 0) {
    const name = el("span", "name", text.bot.standardModel);
    rows.unshift({ element: el("div", "option", markOf(engine), name), model: null });
  }
  // The engine does not have it any more, but the bot still does.
  if (isPlaying && player.model && catalog && words.length === 0 && !models.some(({ id }) => id === player.model)) {
    rows.unshift({ element: drawRow({ id: player.model, name: player.model, vendor: "", efforts: [] }, false, engine), model: player.model });
  }
  const chosen = rows.findIndex(({ model }) => {
    return isPlaying && (model === player.model || (model === null && player.model === catalog?.default));
  });
  rows.forEach(({ element }, index) => {
    element.id = `model-${index}`;
    element.setAttribute("role", "option");
    element.setAttribute("aria-selected", String(index === chosen));
  });
  list.replaceChildren(...rows.map(({ element }) => element));
  status.textContent = asked.has(engine)
    ? text.bot.loading
    : failed.has(engine) || (catalog && models.length === 0)
      ? text.bot.noModels[engine]
      : catalog && rows.length === 0
        ? text.bot.nothingFound
        : "";
  list.hidden = rows.length === 0;
  reach(chosen >= 0 && words.length === 0 ? chosen : rows.length > 0 ? 0 : -1, true);
  drawEffort();
}

function drawRow(model: Model, isDefault: boolean, engine: Engine): HTMLElement {
  const row = el("div", "option", markOfModel(model, engine), el("span", "name", model.name));
  if (isDefault) row.append(el("span", "tag", text.bot.isDefault));
  if (model.vendor) row.append(el("span", "vendor", model.vendor));
  return row;
}

function reach(index: number, isInSight: boolean): void {
  active = index;
  rows.forEach(({ element }, other) => element.classList.toggle("active", other === index));
  const row = rows[index]?.element;
  if (row) search.setAttribute("aria-activedescendant", row.id);
  else search.removeAttribute("aria-activedescendant");
  if (isInSight) row?.scrollIntoView({ block: "nearest" });
}

function pick(model: string | null): void {
  const engine = shown;
  // The same word can mean something else in another engine.
  player = { engine, model, effort: engine === player.engine ? player.effort : null };
  if (!current()?.efforts.some(({ id }) => id === player.effort)) player.effort = null;
  const reached = active;
  drawSummary();
  drawList();
  reach(Math.min(reached, rows.length - 1), true);
  follow?.(player);
}
