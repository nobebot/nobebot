import { invoke } from "@tauri-apps/api/core";
import { avatar } from "../figure";
import { calendar, locale, numbers, short, sumOf } from "./calendar";
import { defaultName } from "./cast";
import { el } from "./dom";
import { markOfModel } from "./models";
import { markOf, PROVIDERS } from "./providers";
import { fact, group, tiles } from "./rows";
import { text } from "./text";
import type { Stats, Tokens } from "./view";

/** What the app writes down if an engine does not say what its default model is. */
const DEFAULT = "default";

const days = new Intl.DateTimeFormat(locale, { dateStyle: "long", timeZone: "UTC" });

/** What the user has done in this profile. Everything is counted on this computer. */
export async function drawStats(): Promise<HTMLElement[]> {
  const stats = await invoke<Stats>("stats");
  const { title, help, none } = text.stats;
  const about = help(days.format(new Date(stats.since)));
  if (stats.messages === 0) return [group(title, about, el("p", "setting quiet", none))];
  return [group(title, about, totals(stats), calendar(stats), ...favorites(stats)), usage(stats)];
}

function totals({ messages, active_days, streak, longest_streak }: Stats): HTMLElement {
  const { labels, days } = text.stats;
  return tiles([
    [labels.messages, numbers.format(messages)],
    [labels.activeDays, numbers.format(active_days)],
    [labels.streak, days(streak)],
    [labels.longest, days(longest_streak)],
  ]);
}

function favorites({ model, bot }: Stats): HTMLElement[] {
  const { labels, turns } = text.stats;
  const rows: HTMLElement[] = [];
  if (model) {
    const about = `${text.engines[model.engine]}, ${turns(model.turns, numbers.format(model.turns))}`;
    const isDefault = model.id === DEFAULT;
    const mark = isDefault ? markOf(model.engine) : markOfModel(model, model.engine);
    rows.push(fact(labels.model, about, mark, isDefault ? text.stats.defaultModel : model.name));
  }
  if (bot) {
    const name = bot.name || defaultName(bot.role);
    rows.push(fact(labels.bot, turns(bot.turns, numbers.format(bot.turns)), avatar(bot), name));
  }
  return rows;
}

/** What the engines have really said about themselves. */
function usage(stats: Stats): HTMLElement {
  const { noTokens, unused, use } = text.stats;
  const rows = PROVIDERS.map((engine) => {
    const known = stats.engines.find((count) => count.engine === engine);
    const row = known?.tokens
      ? fact(text.engines[engine], describe(known.tokens), short.format(sumOf(known.tokens)))
      : fact(text.engines[engine], known ? noTokens : "", known ? "" : unused);
    row.querySelector("b")!.prepend(markOf(engine));
    return row;
  });
  return group(use, "", ...rows);
}

function describe(tokens: Tokens): string {
  const { input, cached, written, output } = text.stats;
  const parts: [string, number][] = [
    [input, tokens.input],
    [cached, tokens.cached],
    [written, tokens.written],
    [output, tokens.output],
  ];
  return parts.map(([label, count]) => `${label}: ${numbers.format(count)}`).join(", ");
}
