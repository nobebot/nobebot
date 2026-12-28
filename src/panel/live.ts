import type { BotState } from "../animation";
import { avatar, LiveAvatar } from "../figure";
import { partner } from "./cast";
import { find } from "./dom";
import type { Bot, Update } from "./view";

/** Above the conversation with a single bot. */
export const head = new LiveAvatar();
/**
 * Whoever has said something last, or works on the last task. Everybody above only shows
 * what was, and stays still.
 */
const last = new LiveAvatar();
/** The picture that it stands for. */
let replaced: HTMLCanvasElement | undefined;
/** Whose pictures they are. */
const owners = new WeakMap<Element, number>();
const items = find("items", HTMLElement);

/** A picture of a bot in the conversation. */
export function avatarOf(bot: Bot): HTMLCanvasElement {
  const picture = avatar(bot);
  owners.set(picture, bot.id);
  return picture;
}

export function showLive(update: Update, pose: (bot: Bot, update: Update) => BotState): void {
  const bot = partner();
  if (bot) head.show(bot, pose(bot, update));

  const newest = [...items.querySelectorAll<HTMLCanvasElement>(".avatar")].at(-1);
  if (newest !== last.element) {
    if (last.element.isConnected && replaced) last.element.replaceWith(replaced);
    replaced = newest;
  }
  const speaker = update.bots.find(({ id }) => replaced && id === owners.get(replaced));
  if (!speaker) return;
  last.show(speaker, pose(speaker, update));
  if (!last.element.isConnected) replaced?.replaceWith(last.element);
}
