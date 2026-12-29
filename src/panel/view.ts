import type { BotColor, BotShape } from "../../assets/shapes";

/** What the app sends to the panel. Must match src-tauri/src/panel/view.rs. */
export interface Update {
  team: number;
  teams: Team[];
  /** The tab that everything else is about. */
  tab: number;
  /** Those of the team. */
  tabs: Tab[];
  /** Who has to finish before anybody can work in this tab, because it is in the same folder. */
  blocked: OtherTab | null;
  /** Another tab where somebody waits for the user. */
  needy: OtherTab | null;
  /** How many tabs of the last time could be opened again. */
  shelved: number;
  folder: Folder | null;
  /** The boss is the first one. */
  bots: Bot[];
  /** In the conversation about a card, this bot works with something else than it says. */
  swap: [bot: number, player: Player] | null;
  /** The card that the tab is about. */
  card: number | null;
  /** That of the folder. Nothing without one. */
  board: Board | null;
  /** Bots that are gone, but still appear in the conversation. */
  former: Bot[];
  phase: "ready" | "starting" | "working" | "stopping";
  /** Whose turn it is. */
  active: number;
  waiting: boolean;
  /** The conversation that the user looks at. */
  talk: Talk;
  /** Where somebody works. */
  place: Talk;
  /** Where something has ended while the user was looking elsewhere. */
  news: Talk[];
  /** Who has reported to the boss since the last message to the team. */
  reported: number[];
  /** Whose task for the team was not finished. */
  interrupted: number | null;
  /** The beginning of the last thing that every bot has said, as Markdown. */
  lines: Partial<Record<number, string>>;
  orders: Count;
  fixes: Count;
  steps: Step[];
  /** What is different in the folder since the team began to work. */
  /** Only about this tab. */
  changes: Changes;
  together: FolderChanges;
  /** What the card of the tab has changed. In the conversation, it takes the place of `changes`. */
  work: CardWork | null;
  /** Nobody asks the user about anything in this folder. */
  unasked: boolean;
  /** Commands that the user has allowed for good in this folder. */
  allowed: { command: string; place: string; here: boolean }[];
  /** `items` replace everything in the conversation from this position on. */
  first: number;
  items: Item[];
}

/** What the user has decided about the bots in a folder, see src-tauri/src/panel/folder.rs. */
export type Access = "normal" | "read_only" | "closed" | "unasked";

/** With one bot, or `null` for the whole team. */
export type Talk = number | null;

/** What the user wants to have done in a folder, see src-tauri/src/panel/board. */
export interface Board {
  folder: string;
  /** Where the cards start from, as far as the app has looked. */
  branch: string | null;
  /** Why no card can start, and what git has said. */
  problem: [GitProblem, string] | null;
  /** Takes one card after the other. */
  auto: boolean;
  /** The card that has ended that. */
  stopped_by: number | null;
  /** The card that has to move on before the next one starts by itself. */
  waits_for: number | null;
  /** Where something has happened while the user was away. */
  news: number[];
  /** In every column, the first one comes first. */
  cards: Card[];
}

export type Column = "queue" | "progress" | "review" | "done";

export interface Card {
  id: number;
  title: string;
  text: string;
  /** What it will probably change, as far as somebody has said so. */
  files: string[];
  /** The card that has to be done first, because both change the same files. */
  after: number | null;
  column: Column;
  team: number;
  /** Nobody for the whole team. */
  bot: number | null;
  /** What it works with here instead of its own choice. */
  player: Player | null;
  /** The bot, or the boss, with the model that it uses here. */
  worker: Bot;
  /** The conversation about it. */
  tab: number | null;
  /** What the app itself does with it at the moment. */
  doing: Doing | null;
  working: boolean;
  /** Somebody waits for a decision. */
  waiting: boolean;
  /** The work is done, but has to be put together with the branch of the user. */
  solving: boolean;
  /** Soon the app looks whether it still fits to the branch of the user. */
  behind: boolean;
  stop: CardStop | null;
  tests: Tests;
  /** How to test the project. */
  commands: string[];
  branch: string | null;
  /** The branch where it goes. */
  base: string | null;
  size: { files: number; added: number; removed: number };
  /** Different whenever its changes are. Nothing as long as nobody knows them. */
  version: string | null;
  /** They look like secrets, so they are not on the branch. */
  left_out: string[];
  acceptable: boolean;
}

export type Doing = "preparing" | "finishing" | "updating" | "testing" | "accepting" | "removing";

export type Tests = "unknown" | "missing" | "waiting" | "passed" | "failed" | "not_installed" | "too_slow";

/** Why nobody goes on with a card, or what the user should know about it. */
export type CardStop =
  | { why: "question" | "stopped" | "busy" | "updated" | "changed" }
  | { why: "failed"; notice: NoticeCode; engine: Engine; detail: string | null }
  | { why: "git"; problem: GitProblem; detail: string }
  | { why: "conflict"; files: string[] }
  /** The bot has tried to solve it. Without files, the tests have failed afterwards. */
  | { why: "unsolved"; files: string[] };

export type GitProblem =
  | "no_git"
  | "no_commit"
  | "no_branch"
  | "no_identity"
  | "not_committed"
  | "wrong_branch"
  | "unmerged"
  | "no_base"
  | "local_changes"
  | "no_place"
  | "read_only"
  | "no_access"
  | "git";

/** What the user can say about a card. Matches `Draft` in src-tauri/src/panel/board/mod.rs. */
export interface CardDraft {
  title: string;
  text: string;
  files: string[];
  bot: number | null;
  player: Player | null;
}

/** Matches `Action` in src-tauri/src/panel/board/commands.rs. */
export type BoardAction =
  | { do: "look" | "set_up_git" | "start" | "dismiss" }
  | { do: "add"; cards: CardDraft[] }
  | { do: "change"; card: number; draft: CardDraft }
  | { do: "move"; card: number; before: number | null }
  | { do: "set_auto"; on: boolean }
  | { do: "continue" | "solve" | "stop" | "test" | "accept"; card: number }
  | { do: "reject"; card: number; wish: string }
  | { do: "remove"; card: number; with_branch: boolean };

export interface Changes {
  files: Change[];
  /** How many there are, because `files` may not contain all of them. */
  total: number;
  /** The folder is too big, so there may be more. */
  partial: boolean;
  /** The message that led to the last changes of the bots. */
  last_task: string | null;
}

/** What a card has changed since it has left the branch of the user, or what that has got from it. */
export interface CardWork {
  /** "failed" if git cannot tell. */
  state: "looking" | "known" | "failed";
  files: WorkFile[];
  /** Of all files, because `files` may not contain all of them. The same as on the board. */
  size: Card["size"];
}

/** Its path is that in the repository. */
export interface WorkFile extends Change {
  /** How the tab calls the file, if it is in its folder. */
  own: string | null;
}

/** What is different in the folder of the user, also if the tab is about a card. */
export interface FolderChanges {
  /** "git" for everything that is not committed. Without git, only what the conversations there know. */
  source: "git" | "chats" | "looking" | "failed";
  files: FolderChange[];
  /** Of all files, because `files` may not contain all of them. */
  size: Card["size"];
  /** There may be more. */
  partial: boolean;
}

export interface FolderChange extends Change {
  /** How the tab calls the file. Nothing if there is no tab in the folder. */
  own: string | null;
  /** The tab that knows what the bots have done, and can take it back. */
  tab: number;
  /** Whose bots have changed it since the app has started. Nobody if it is not known. */
  teams: Author[];
}

export interface Author {
  team: number;
  /** Otherwise it changed while a command of a bot ran, and somebody else could have done it. */
  sure: boolean;
}

export interface Change {
  /** Relative to the folder. */
  path: string;
  kind: "added" | "changed" | "removed";
  lines: { counted: { added: number; removed: number } } | NoPreview;
  /** Bots have changed it, and that can perhaps be taken back. */
  undo: boolean;
}

/** Which commits the user wants to see. */
export type HistoryFilter = "all" | "main" | { card: number };

/** Matches `History` in src-tauri/src/panel/board/repo/history.rs. */
export interface History {
  /** Different whenever something else would be shown. */
  version: string;
  /** Nothing if the user has checked out a commit instead of a branch. */
  branch: string | null;
  head: string | null;
  /** As far as this computer knows. */
  upstream: { name: string; ahead: number; behind: number } | null;
  main: string | null;
  /** The newest one comes first. */
  commits: Commit[];
  cards: TracedCard[];
  has_more: boolean;
}

export interface Commit {
  id: string;
  parents: string[];
  title: string;
  author: string;
  /** In seconds since 1970. */
  time: number;
  /** Without the branches of the cards. */
  refs: { name: string; is_remote: boolean }[];
  /** The card that it was made for. */
  card: number | null;
  /** The main branch was here at some time. */
  is_main: boolean;
  /** It only shows where the card comes from. */
  is_edge: boolean;
}

/** Where a card is in the graph. */
export interface TracedCard {
  card: number;
  /** Its newest commit, or the one that it starts from. */
  head: string;
  /** Where it starts from, if that is in the list. */
  from: string | null;
  has_commits: boolean;
  /** When the user has accepted it, if git still knows. In seconds since 1970. */
  entered: number | null;
  /** There is something in its worktree that is not in a commit. */
  is_dirty: boolean;
}

/** Something in the history that the user can open: a commit, or what a card has not committed yet. */
export type Moment = { commit: string } | { draft: number };

export interface MomentChanges {
  /** What the commit says below its title. */
  body: string;
  files: Change[];
}

/** What would happen if the user took back changes of the bots. */
export interface UndoPlan {
  id: number;
  files: UndoStep[];
}

export interface UndoStep {
  path: string;
  action: UndoAction;
  /** Why it stays as it is. */
  obstacle: Obstacle | null;
  /** The command that has changed it. */
  during: string | null;
  /** It goes back to a version of the user, not to the first one. */
  keeps_yours: boolean;
}

export type UndoAction = "delete" | "bring_back" | "rewrite";

export type Obstacle =
  | "changed_since"
  | "changed_between"
  | "too_big"
  | "secret"
  | "unreadable"
  | "unknown"
  | "not_a_file"
  | "failed";

export interface UndoReport {
  done: string[];
  kept: [string, Obstacle][];
}

/** Why the panel cannot show what has changed in a file. */
export type NoPreview = "binary" | "too_big" | "secret" | "unreadable";

export interface Diff {
  hunks: DiffLine[][];
  /** There is more than this. */
  is_cut: boolean;
}

export interface DiffLine {
  kind: "same" | "added" | "removed";
  number: number;
  text: string;
}

export interface Team {
  id: number;
  /** Empty for the first team, until the user gives it a name. */
  name: string;
  busy: boolean;
  waiting: boolean;
  /** About the conversations of the user, without those about cards. */
  talk: { waiting: boolean; news: boolean };
}

/** Another tab, maybe of another team. */
export interface OtherTab {
  team: number;
  tab: number;
  name: string;
  waiting: boolean;
}

/** A conversation with a team, in a folder. */
export interface Tab {
  id: number;
  /** Empty until the user gives it one. */
  name: string;
  /** How the conversation begins. Empty if there is none. */
  title: string;
  folder: string | null;
  busy: boolean;
  waiting: boolean;
  /** Something has ended while the user was looking elsewhere. */
  news: boolean;
  /** Nobody has said anything yet. */
  empty: boolean;
  /** It is about this card of the board. */
  card: number | null;
}

/** Why a model has not written anything. Matches `Problem` in src-tauri/src/panel/writer.rs. */
export interface WriterProblem {
  code:
    | "not_installed"
    | "unsupported"
    | "not_signed_in"
    | "limit"
    | "switched_off"
    | "no_model"
    | "rules_ignored"
    | "cancelled"
    /** Only when the boss splits a goal. */
    | "not_trusted"
    | "no_cards"
    /** Only when a model proposes a team. */
    | "no_team"
    | "failed";
  /** What the engine has said about it. */
  detail: string;
}

/** Must match src-tauri/src/team.rs. */
export interface Bot {
  id: number;
  role: Role;
  /** Empty for the name of the role. */
  name: string;
  shape: BotShape;
  color: BotColor;
  engine: Engine;
  /** `null` for the default of the engine. */
  model: string | null;
  /** `null` for the default of the engine. */
  effort: string | null;
  /** What it has to do. Only `custom` has to have it. */
  job: string;
  /** Everything off for everybody but `custom`. */
  may: Permissions;
}

export type Role = "boss" | "builder" | "tester" | "reviewer" | "designer" | "custom";

/** Which program and model a bot works with. */
export type Player = Pick<Bot, "engine" | "model" | "effort">;

/** What the user has switched on for a bot with a role of their own. */
export interface Permissions {
  read: boolean;
  /** Not without `read`. */
  edit: boolean;
  run: boolean;
}

export interface Folder {
  path: string;
  /** It may be gone, or on a drive that is not connected. */
  exists: boolean;
  git: boolean;
  /** The user trusts the folder. */
  trusted: boolean;
  /** Files that would run programs without asking, and are new to the user. */
  programs: string[];
  ready: boolean;
  access: Access;
  /** The folder that the user has decided about, if it is another one. */
  because_of: string | null;
}

/** What the user has to decide before the team can work in a folder. */
export interface TrustQuestion {
  id: number;
  path: string;
  /** Where the folder really is, if the path is a link. */
  real: string | null;
  git: boolean;
  /** Files that run programs without asking. */
  programs: string[];
  /** Settings of the repository with which git runs programs, as `name = value`. */
  git_programs: string[];
  /** The user trusts the folder, and this is only about something new there. */
  trusted: boolean;
}

/** A bot that a model proposes. Matches `Recruit` in src-tauri/src/panel/recruit.rs. */
export interface Recruit extends Player {
  role: Role;
  /** Empty for the name of the role. */
  name: string;
  /** What it is there for, in one sentence. */
  why: string;
}

/** One that the user has agreed to. */
export interface Hire extends Recruit {
  shape: BotShape;
  color: BotColor;
}

/** What the user needs. */
export interface TeamWish {
  goal: string;
  folder: string | null;
  /** Who puts the team together. */
  player: Player;
  /** Everybody plays with this one. */
  shared: Player | null;
  /** The proposal as the user has left it, and what is wrong with it. */
  before: Recruit[];
  change: string;
}

export interface TeamProposal {
  name: string;
  /** The boss is the first one. */
  bots: (Recruit & {
    /** The model that it should have had, if the user does not have it. Empty if nobody has said. */
    instead_of: string | null;
  })[];
  /** How many were left out because somebody else does the same. */
  twice: number;
  /** Because there was no telling what they are for, or because of too many. */
  dropped: number;
  /** What the model got to know about the folder. */
  read: { names: number; total: number; configs: string[] } | null;
}

/** A folder that the user has connected at some time. */
export interface KnownFolder {
  path: string;
  name: string;
  /** It may be gone, or on a drive that is not connected. */
  exists: boolean;
  /** The user has agreed that the bots may work there. */
  trusted: boolean;
  /** What the user has chosen for it. */
  access: Access;
  /** Another folder, and what holds here because of it. */
  limit: { access: Access; folder: string } | null;
}

/** A folder that the user looks into, see src-tauri/src/panel/browse.rs. */
export interface Place {
  /** Empty for the list of all drives, which is no folder. */
  path: string;
  parent: string | null;
  folders: { name: string; path: string }[];
  /** Empty if the user looks for a folder. */
  files: { name: string; path: string }[];
}

export type FileKind = "text" | "image" | "audio" | "video" | "pdf" | "other";

/** A file that belongs to a message. It stays where it is, see src-tauri/src/panel/attach.rs. */
export interface Attachment {
  path: string;
  name: string;
  kind: FileKind;
  /** For example `image/png`. */
  mime: string;
  size: number;
}

export type FileProblem = "not_found" | "no_access" | "not_a_file" | "secret" | "too_big" | "too_many" | "failed";

/** Either the file, or why it cannot be part of a message. */
export interface Added {
  path: string;
  file: Attachment | null;
  problem: FileProblem | null;
}

export interface Refused {
  path: string;
  problem: FileProblem;
}

/** What the panel can do with a file, see src-tauri/src/panel/preview.rs. */
export interface Shown {
  file: Attachment;
  can_show: boolean;
  can_open: boolean;
}

export interface Media {
  /** Whether the page may play anything at all. Otherwise it would crash. */
  ready: boolean;
  /** For the terminal, to get more formats. */
  command: string | null;
}

/** Nobody tells about some models. */
export type Support = "yes" | "unknown" | "no";

/** What a bot can do with files. Text always works. */
export type Takes = Record<"image" | "audio" | "video" | "pdf", Support>;

/** What the user looks for. */
export type Wanted = "folders" | "pictures" | "files";

export type FolderProblem = "not_found" | "no_access" | "exists" | "bad_name" | "bad_picture" | "failed";

export type Engine = "opencode" | "antigravity" | "claude" | "codex";

/** Something to choose from, in the words of the engine. */
export interface Choice {
  id: string;
  name: string;
}

export interface Model extends Choice {
  /** Who offers it. Empty if the engine does not say. */
  vendor: string;
  /** How much it can be told to think. Empty if there is no choice. */
  efforts: Choice[];
}

/** What an engine offers. */
export interface Catalog {
  models: Model[];
  /** The model that it uses without a choice, if it tells. */
  default: string | null;
}

/** Whether an engine can be used, see src-tauri/src/install. */
export interface EngineState {
  engine: Engine;
  is_on: boolean;
  /** The user has to agree before it is switched on. */
  is_experimental: boolean;
  installed: Installed | null;
  /** The version that the engine was tested with. */
  tested: string;
  /** Nothing if everything is fine, or if the user has to do it. */
  offer: Offer | null;
  /** Only for a program that is not there. Nothing if there is none for this computer. */
  install: Instructions | null;
  /** The command for the terminal. Nothing without the program. */
  sign_in: string | null;
  /** `null` if the program has no way to say it. */
  is_signed_in: boolean | null;
}

export interface Installed {
  /** `null` if the program did not say. */
  version: string | null;
  path: string;
  /** Compared with the tested version. */
  standing: "tested" | "older" | "newer" | "unknown";
}

/** How the publisher of a program installs it. */
export interface Instructions {
  command: string;
  /** The servers that it uses, the one with the instructions first. */
  sources: string[];
  docs: string;
  target: string;
  /** In bytes, and only about. */
  size: number | null;
}

/** What the app can do about an older program. */
export interface Offer {
  way: "download" | "npm";
  /** In bytes. */
  size: number;
  source: string;
  target: string;
  /** Whose signature the system checks as well. */
  signer: string | null;
  /** The first number of the version changes. */
  is_big_step: boolean;
}

export type InstallProgress = 
  | { stage: "download"; done: number; size: number }
  | { stage: "install" }
  /** What the installer of a publisher says, in its own words. */
  | { stage: "say"; line: string }
  | { stage: "part"; percent: number };

/** Why a program was not installed. */
export interface InstallFailure {
  problem: InstallProblem;
  /** What the installer has said at the end, or what is missing. */
  detail: string | null;
}

export type InstallProblem =
  | "busy"
  | "nothing_to_do"
  | "cancelled"
  | "no_connection"
  | "wrong_file"
  | "wrong_signature"
  | "cannot_write"
  | "installer_failed"
  | "does_not_work"
  | "missing_tool"
  | "took_too_long";

/** A version of NobeBot that is newer than this one, see src-tauri/src/update.rs. */
export interface NewVersion {
  version: string;
  /** Markdown. */
  notes: string;
  /** This copy cannot replace itself, so the user has to download the new one. */
  by_hand: boolean;
}

export type UpdateProgress =
  | { stage: "download"; done: number; size: number | null }
  | { stage: "install" };

export type UpdateProblem =
  | "busy"
  | "nothing_to_do"
  | "cancelled"
  | "no_connection"
  | "no_release"
  | "no_file"
  | "wrong_signature"
  | "cannot_write"
  | "refused"
  | "failed";

/** Why no terminal was opened for signing in. */
export type SignInProblem = "not_installed" | "no_terminal";

export interface Count {
  used: number;
  limit: number;
}

export type Item =
  | { type: "user"; text: string; files?: Attachment[] }
  | { type: "agent"; bot: number; text: string }
  | {
      type: "order";
      to: number;
      text: string;
      number: number;
      limit: number;
      /** What the bot has told the boss in the end, as Markdown. */
      report: string | null;
    }
  | ({ type: "question" } & Question)
  | { type: "notice"; code: NoticeCode; engine: Engine; detail: string | null };

export interface Question {
  id: number;
  bot: number;
  kind: StepKind;
  target: string;
  place: string | null;
  options: { id: string; kind: string }[];
  answer: string | null;
}

/** Something the user has allowed for good in OpenCode. */
export interface Approval {
  id: string;
  action: string;
  resource: string;
  /** It covers more than one thing. */
  broad: boolean;
}

export type NoticeCode =
  | "not_installed"
  | "unsupported"
  | "not_signed_in"
  | "limit"
  | "failed"
  | "crashed"
  | "forgotten"
  | "compacted"
  | "not_compacted"
  | "new_memory"
  | "only_in_team"
  | "not_trusted"
  | "switched_off"
  | "no_model"
  | "blocked"
  | "closed"
  | "access_changed"
  | "unasked"
  | "old_approval"
  | "skill_changed"
  | "rules_ignored"
  | "stopped"
  | "too_long"
  | "refused"
  | "no_more_orders"
  | "no_more_fixes";

export interface Step {
  bot: number;
  kind: StepKind;
  target: string;
  status: "running" | "done" | "failed" | "stopped";
}

export type StepKind = "read" | "search" | "edit" | "run" | "test" | "fetch" | "other";

export type Language = "polish" | "english";

/** How to send a message. The other way makes a new line. */
export type SendKey = "enter" | "ctrl_enter";

/** Whose window the user chooses folders and files in. */
export type Picker = "system" | "app";

export type TextSize = "small" | "normal" | "large" | "huge";

/** Where the dock is until the user drags it somewhere else. */
export type Edge = "bottom" | "top" | "left" | "right";

export type DockSize = "small" | "medium" | "large";

/** What the user can change, see src-tauri/src/settings.rs. */
export interface Preferences {
  language: Language;
  /** The bots do everything without asking, in every folder. */
  never_ask: boolean;
  /** What new bots work with, also those of a new team. */
  new_bot: Player;
  /** Whether the bots are on the desktop, see src/dock. */
  dock: boolean;
  dock_edge: Edge;
  dock_size: DockSize;
  dock_hides: boolean;
  send_with: SendKey;
  picker: Picker;
  show_steps: boolean;
  restore_tabs: boolean;
  text_size: TextSize;
  /** Whether icons, bots and the like stay where they are, whatever the system says. */
  less_motion: boolean;
  /** Whether what moves is blurred, and how much, in percent. See src/blur.ts. */
  motion_blur: boolean;
  blur_strength: number;
  /** What the system tells the user when they are not looking at the panel, and whether there is a sound. */
  notify: { question: boolean; permission: boolean; done: boolean; failed: boolean; sound: boolean };
  /** Whether the computer may not fall asleep while a bot works. */
  keep_awake: boolean;
  /** Whether to ask before quitting while a bot works. */
  confirm_quit: boolean;
}

export interface Settings extends Omit<Preferences, "language"> {
  /** Nothing until the user chooses one. Then it is the language of the system. */
  language: Language | null;
  profile: Profile;
  /** The window for the first start is not needed any more. */
  was_welcomed: boolean;
  /** Whether the app looks for new versions of itself. For all profiles. */
  looks_for_updates: boolean;
  version: string;
  /** For example "linux" and "x86_64". */
  system: [os: string, processor: string];
  webview: string | null;
}

/** Somebody with teams, settings and statistics of their own, see src-tauri/src/profiles.rs. */
export interface Profile {
  /** Never changes. */
  id: string;
  /** Empty until the user gives it one. */
  name: string;
  shape: BotShape;
  color: BotColor;
  /** There is a picture to show instead of the shape. */
  has_picture: boolean;
  is_first: boolean;
  is_current: boolean;
}

export type ProfileProblem = "busy" | "in_use" | "too_many" | "bad_picture" | "failed";

/** Counted on this computer, see src-tauri/src/stats.rs. Days look like "2026-12-24". */
export interface Stats {
  today: string;
  /** When the app has begun to count. */
  since: string;
  messages: number;
  active_days: number;
  streak: number;
  longest_streak: number;
  /** How many messages there were, on the days when there were any. */
  days: Partial<Record<string, number>>;
  /** Those with the most turns. */
  model: { engine: Engine; id: string; name: string; turns: number } | null;
  bot: { id: number; name: string; role: Role; shape: BotShape; color: BotColor; turns: number } | null;
  engines: { engine: Engine; turns: number; tokens: Tokens | null }[];
  /** The first day of `work`. Nothing is known about the bots on the days before it. */
  work_since: string | null;
  /** What the bots have done, on the days when there was anything. */
  work: Partial<Record<string, { turns: number; tokens: Tokens | null; bot: Stats["bot"] }>>;
}

export interface Tokens {
  /** Without what was read from the cache or written to it. */
  input: number;
  cached: number;
  written: number;
  output: number;
}

/** What the screen with the skills shows, see src-tauri/src/skills/commands.rs. */
export interface Library {
  skills: Skill[];
  teams: SkillTeam[];
}

/** Everybody who could use a skill. */
export interface SkillTeam {
  id: number;
  name: string;
  bots: Bot[];
}

export interface Skill {
  id: number;
  name: string;
  description: string;
  source: SkillSource;
  license: SkillLicense;
  files: SkillFile[];
  /** The user has changed it since it was copied. */
  is_edited: boolean;
  /** Somebody has changed the files outside of the app, so no bot gets it. */
  is_changed: boolean;
  bots: { bot: number; reach: SkillReach }[];
}

/** All of it, only what is in `SKILL.md`, or nothing because that is too long. */
export type SkillReach = "files" | "text" | "nothing";

export type SkillSource =
  | { kind: "own" }
  | { kind: "folder"; path: string }
  | {
      kind: "github";
      /** With its owner. */
      repo: string;
      /** A branch or a tag. Nothing for the one that the repository shows first. */
      reference: string | null;
      commit: string;
      /** Empty if the skill is the whole repository. */
      path: string;
    };

export interface SkillLicense {
  /** What `SKILL.md` says. */
  name: string | null;
  /** What is in the file with the license. */
  text: string | null;
}

/** Somebody could run a script, and nobody can read what is `binary`. */
export type SkillFileKind = "text" | "script" | "binary";

export interface SkillFile {
  path: string;
  size: number;
  kind: SkillFileKind;
  hash: string;
}

/** Nothing if it is no text. */
export interface SkillText {
  text: string | null;
  is_cut: boolean;
}

/** What there is in a folder or in a repository. */
export interface FoundSkills {
  draft: number;
  source: SkillSource;
  skills: FoundSkill[];
  /** The paths of those that are in the library. */
  known: string[];
}

export interface FoundSkill {
  path: string;
  name: string;
  description: string;
  /** Why it cannot be added. */
  flaw: SkillFlaw | null;
}

export interface SkillReview {
  text: SkillText;
  files: SkillFile[];
  license: SkillLicense;
  /** What it would like to be allowed, and nobody gives it. */
  ignored: string[];
}

export interface SkillUpdate {
  /** Nothing if there is nothing new. */
  draft: number | null;
  source: SkillSource;
  files: { path: string; change: Change["kind"]; kind: SkillFileKind; added: number; removed: number }[];
  license: SkillLicense;
  is_license_new: boolean;
  ignored: string[];
}

/** Why something cannot be a skill. */
export type SkillFlaw =
  | { code: "no_main" | "not_text" | "no_name" | "no_description" | "too_many" | "too_much" }
  | { code: "link" | "outside" | "bad_name" | "strange" | "too_big"; file: string };

export type SkillProblem =
  | {
      problem: "bad_link" | "not_found" | "moved" | "no_connection" | "too_big" | "no_skills" | "cancelled" | "outdated" | "changed" | "failed";
    }
  | { problem: "flawed"; flaw: SkillFlaw };
