import type { BotColor, BotShape } from "../../assets/shapes";
import type { Engine, NoticeCode, Question, Role, StepKind, Talk } from "../panel/view";

/** What the app sends to the dock. Must match `DockView` in src-tauri/src/panel/view.rs. */
export interface Update {
  /** The team that the user has chosen. */
  team: number;
  teams: Team[];
}

export interface Team {
  id: number;
  /** Empty for the first team, until the user gives it a name. */
  name: string;
  /** The boss is the first one. */
  bots: Bot[];
}

/** A bot, and the tab where the most important thing happens to it. */
export interface Bot {
  id: number;
  role: Role;
  /** Empty for the name of the role. */
  name: string;
  shape: BotShape;
  color: BotColor;
  tab: number;
  /** Only if the team has more than one. Empty if nobody has said anything there. */
  tab_name: string | null;
  /** Why it cannot get a message now. */
  obstacle: Obstacle | null;
  mood: Mood;
  /** Where messages to it belong. */
  talk: Talk;
  task: string;
  /** What it is doing right now. */
  step: [StepKind, string] | null;
  /** What it has said last, if there is no step. */
  said: string;
  /** What went wrong, and what the bot is played by. */
  notice: [NoticeCode, Engine] | null;
  /** Whose report the boss waits for. */
  awaits: number | null;
  /** Only if the bot has made a list itself. */
  progress: { done: number; total: number } | null;
  entries: Entry[];
  question: Question | null;
  /** The user has pressed stop. */
  stopping: boolean;
}

export type Mood = "free" | "done" | "failed" | "working" | "waiting";

/** The folder has to be chosen first, the team works, or another tab works in the same folder. */
export type Obstacle = "folder" | "busy" | "blocked";

export interface Entry {
  /** In milliseconds since 1970. */
  at: number;
  what: What;
  /** For example the file. */
  target: string;
}

export type What = StepKind | "task" | "asked" | "refused" | "question" | "done" | "failed" | "stopped";

/** Must match src-tauri/src/news.rs. */
export type News = "question" | "permission" | "done" | "failed";

export interface NewsAbout {
  tab: number;
  bot: number;
  news: News;
}
