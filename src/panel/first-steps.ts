import { invoke } from "@tauri-apps/api/core";
import { bots, nameOf, partner, playerOf, tell } from "./cast";
import { button, el } from "./dom";
import { icon } from "./icons";
import { prefer, settings } from "./own";
import { checkProviders, configureProviders, isUsable, PROVIDERS, stateOf, watchProviders } from "./providers";
import { text } from "./text";
import type { Bot, Engine } from "./view";

/** What a bot misses before it can begin. */
type Obstacle = { bot: Bot; engine: Engine; state: keyof typeof text.first.why };

/** Puts the last message back into its field, because nobody has worked on it. */
let writeAgain = () => {};
/** Nobody looks before the first conversation without messages. */
let hasLooked = false;
/** The card says that something is missing, which the user may change outside of the app. */
let isShown = false;

export function setUpFirstSteps(redraw: () => void, again: () => void): void {
  writeAgain = again;
  watchProviders(redraw);
  // The user may have just signed in.
  window.addEventListener("focus", () => {
    if (isShown) void checkProviders();
  });
}

/** Helps new users to get a program, and gives it to their bots. */
export async function welcome(): Promise<void> {
  if (settings.was_welcomed) return;
  const engine = await configureProviders("welcome");
  await invoke("finish_first_start");
  // Nobody has chosen anything for them yet.
  if (engine) await give(engine, () => true);
}

/** The same for those who have skipped it, or whose program is gone. */
async function prepare(): Promise<void> {
  const engine = await configureProviders("prepare");
  if (!engine) return;
  // What somebody has chosen stays, if it works.
  await give(engine, (used) => !isUsable(used));
  writeAgain();
}

async function give(engine: Engine, isWanted: (used: Engine) => boolean): Promise<void> {
  const player = { engine, model: null, effort: null };
  const isOther = (used: Engine) => used !== engine && isWanted(used);
  if (isOther(settings.new_bot.engine)) await prefer("new_bot", player);
  for (const bot of bots().filter((bot) => isOther(bot.engine))) await tell("change_bot", { bot: { ...bot, ...player } });
}

/** Why the bots in this conversation cannot begin, as far as that is known. */
export function findObstacle(isEmpty: boolean): Obstacle | undefined {
  isShown = false;
  if (!isEmpty) return undefined;
  if (!hasLooked) {
    hasLooked = true;
    void checkProviders();
  }
  const bot = partner();
  for (const each of bot ? [bot] : bots()) {
    const { engine } = playerOf(each);
    const state = stateOf(engine);
    if (state === "ready" || state === "unknown") continue;
    isShown = true;
    return { bot: each, engine, state };
  }
  return undefined;
}

export function drawObstacle({ bot, engine, state }: Obstacle): HTMLElement {
  const { title, uses, why, signedOut, none } = text.first;
  // Somebody new has not chosen any program yet, so its name would not help.
  const isStuck = !PROVIDERS.some(isUsable);
  const almost = PROVIDERS.find((provider) => stateOf(provider) === "signed_out");
  const about = isStuck ? (almost ? signedOut(text.engines[almost]) : none) : `${uses(nameOf(bot), text.engines[engine])} ${why[state]}`;
  return el(
    "div",
    "card",
    el("h2", "", icon("plug"), title),
    el("p", "", about),
    el("div", "buttons", configureButton("primary")),
  );
}

export function configureButton(className = ""): HTMLButtonElement {
  return button(text.providers.configure, className, () => void prepare());
}
