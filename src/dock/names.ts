import { defaultName } from "../panel/cast";
import { noticeText, text } from "../panel/text";
import type { Bot, Entry, Update } from "./view";

export function nameOf(bot: Pick<Bot, "name" | "role">): string {
  return bot.name || defaultName(bot.role);
}

/** For example: Zmienia src/auth.ts. */
function describe(kind: keyof typeof text.steps, target: string): string {
  return target ? `${text.steps[kind]} ${firstLine(target)}` : text.steps[kind];
}

/** What a bot is doing now, or what came of it. Nothing if it is free, because its mood says so. */
export function currentStep(bot: Bot, update: Update): string {
  const { mood, question, step, said, notice, stopping } = bot;
  switch (mood) {
    case "waiting":
      return question ? `${upper(text.questions[question.kind])}: ${firstLine(question.target)}` : said;
    case "working":
      if (stopping) return text.status.stopping;
      return step ? describe(...step) : said || text.status.thinking;
    case "done":
      return said;
    case "failed":
      return notice ? noticeText(...notice) : text.dock.moods.failed;
    case "free": {
      const other = update.teams.flatMap(({ bots }) => bots).find(({ id }) => id === bot.awaits);
      return other ? text.dock.awaits(nameOf(other)) : "";
    }
  }
}

export function describeEntry({ what, target }: Entry): string {
  if (what in text.steps) return describe(what as keyof typeof text.steps, target);
  const event = text.dock.events[what as keyof typeof text.dock.events];
  return target ? `${event}: ${firstLine(target)}` : event;
}

export function upper(words: string): string {
  return words.charAt(0).toUpperCase() + words.slice(1);
}

function firstLine(target: string): string {
  const [first = "", ...rest] = target.split("\n");
  return rest.length > 0 ? `${first} …` : first;
}
