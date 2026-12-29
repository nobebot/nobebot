# Roadmap

What is built, what comes next, and how it works inside. For using NobeBot, see the
[guide](guide.md).

## Stage 1: one bot on the desktop

- [x] App skeleton and CI for Linux, Windows and macOS on Apple Silicon.
- [x] Small always-on-top window that can be dragged and remembers its position. It
      is a dock with all bots now, see stage 3.
- [x] A bot with animations for every state, and a demo mode.
- [x] Local [event receiver](events.md) and state logic, ready for several
      agents at once.
- [x] [OpenCode 2 plugin](../plugins/opencode) that sends events to the receiver.

## Stage 2: main panel

A second, full-size window. The small window on the desktop stays.

Our own look, built around our pixel-art bots. Other apps may inspire the
general feel, but we do not copy their layout or artwork. Only the bots, the logo
and the icon of the app are made of pixels. Everything else is smooth,
and all icons are from [Lucide](https://lucide.dev), under the ISC license. They move
once when the mouse gets to them.

It is built in three steps, and each of them works on its own:

- [x] A dark window with a chat, the progress of the task, and the bot next to
      it.
- [x] A team: a boss, a builder, a tester and a reviewer. From here on, the
      color of a bot does not depend on its state any more. Motion shows the
      state.
- [x] A choice of shapes and colors: eight flat pixel shapes with two eyes, in ten
      colors. The eyes and the motion show the state.

## Stage 3: engines, permissions and your own teams

- [x] **Antigravity next to OpenCode.** The app starts the official, unmodified
      `agy acp`, which the user has installed and signed in to. Every bot has its
      own engine and model.
- [x] **Teams.** Several teams, each with its own folder, bots and conversation.
      Bots are added from five ready-made roles: a boss, a builder, a tester, a
      reviewer and a graphic designer.
- [x] **Roles of your own,** with a description of the job, and switches for
      reading, changing files and running commands. The engines and the app
      enforce the switches. Whatever the description says, it cannot widen them.
      The role belongs to one bot. Reusing it for others is left for later.
- [x] **A team from a description.** A model proposes the bots, their roles and models, and
      the user changes the proposal before anything is created. The app reads the folder for
      it and leaves out secrets, because the rules of the engines only know `.env` files. So
      the model needs no tools, and Antigravity, which has no way to work without them, cannot
      do it. The answer has no words for permissions, and the app ignores them if they are
      there.
- [x] **Chats.** One for the whole team and one for every bot, so that you can
      write to a bot directly. A bot has one memory for both. One bot of a tab works
      at a time, in whichever chat.
- [x] **Saved conversations.** They are tabs, each with a folder of its own. They stay
      on this computer without recognizable secrets, and can be deleted.
- [x] **Folders.** A list of those that the user has chosen, and a question before
      anybody works in a new one.
- [x] **Files in messages,** which stay where they are, and a preview for pictures,
      sound, videos and text.
- [x] **Commands** that begin with a slash, for what the panel can do anyway, and for
      shortening the memory of a bot.
- [x] **A side panel** with the steps and the changed files, instead of the team.
      It can be collapsed, and has room for a terminal later.
- [x] **A calmer look:** nearly black, with one accent. Red is only for errors
      and for bots that do not ask. A card collects the tasks and reports for one message, and says who
      gave none.
- [x] **Settings** for the language, the permissions and what is on the
      desktop. Small bots have a drawing of their own, so that they stay sharp.
- [x] **A dock** instead of the boss on the desktop: all bots with what they do, cards to
      answer, allow and stop, and a list. Progress is only shown if an engine reports it.
- [x] **Permissions** without modes: one set of rules, what the bots may do in a folder,
      and a switch to never ask, which is off and shows a warning. What an engine cannot
      enforce is in the settings.
- [x] **A window for the first start,** also in the settings: which providers to use, what
      is installed, and installing or updating it after a click, without administrator
      rights.
- [x] **Several tabs at once,** also of different teams. Only one works in a folder and
      in what lies in it, because undoing has to know who has changed what.
- [x] **Settings in the whole window,** with categories and a search. The user chooses the key
      that sends, the size of texts, what the system tells them, and whether the tabs of
      the last time open again. There are only settings that do something.
- [x] **One background and pills:** three groups of settings, the buttons of the window in
      the header instead of a title bar on Linux, and the font of the system for titles,
      too. Color is only for bots, states and warnings. New settings: starting with the
      system, staying awake, a sound, less animation, the model of new bots, and clearing
      the history.
- [x] **Local profiles:** conversations, tabs, teams, settings, trusted folders and
      statistics for each. Providers and their sign-ins are shared, because the app does
      not touch them. A profile keeps its ID for good, also for a synchronization that may
      come later. There is no server now.
- [x] **Statistics,** counted on the computer only. Tokens come from what the engines
      say. OpenCode, Claude Code and Codex were checked with the real programs, and
      Antigravity is read as its changelog describes it. Codex and Claude Code tell what a
      whole conversation has used, so the app takes the difference.

### Rules for Antigravity

Checked on 2026-12-23 in the
[FAQ](https://antigravity.google/docs/faq/) and the
[terms](https://antigravity.google/terms/). Check them again before a release.

- Allowed: showing the unmodified program in an interface of our own through the
  Agent Client Protocol.
- Not allowed: using its credentials outside the program, changing or bypassing
  it, using it only as a model for an agent loop of our own, or sharing one
  account between several people.
- So the app never reads, copies or stores its tokens, and never signs in for the
  user. It opens `agy` in a terminal, and only looks at the exit code of
  `agy login --status`. Every bot is a complete Antigravity session. The app only passes messages
  between them.
- Google may use the conversations to improve its products, and its employees may
  read them, unless the user has turned that off. The panel says so where the user
  chooses Antigravity.

### Rules for Claude Code

Checked on 2026-12-24 in the
[legal page](https://code.claude.com/docs/en/legal-and-compliance) of Claude Code.
Check it again before a release.

- Claude Code is an experiment. It is off until the user has seen a warning and agreed,
  because Anthropic has not confirmed that a subscription may be used in this way.
- The app starts the official, unmodified `claude`, which the user has installed and
  signed in to, with options that it offers. It never reads, copies or stores
  credentials, never signs in for the user, and never sends requests to Anthropic
  itself. Whether the user is signed in, it only knows from the documented exit code of
  `claude auth status`.
- The adapter for the Agent Client Protocol is not used. It is one more program between
  the app and the permissions, and not needed.

### Rules for Codex

Checked on 2026-12-27 in the documentation of the
[non-interactive mode](https://learn.chatgpt.com/docs/non-interactive-mode.md) and of
[permissions](https://learn.chatgpt.com/docs/permissions.md). Check it again before a release.

- The app starts the official, unmodified `codex`, which the user has installed and signed in
  to, with the documented `codex exec --json`. It does not use the app server, neither for
  signing in nor for anything else.
- It never reads, copies or stores credentials, and never opens `~/.codex/auth.json`. It
  only looks at the exit code of `codex login status`.
- OpenAI documents `codex exec` for scripts and other programs. It has not confirmed this app.

## Stage 4: task board

- One board for every folder, see `src-tauri/src/panel/board`. Priority is set by dragging
  cards, or with the keyboard.
- A card is a conversation in a git worktree, so permissions, trust and the switches of
  the bots work there without rules of their own.
- The app makes the commits, runs the tests and merges, never a bot. It never pushes, never
  forces, and only moves the branch of the user forward when they accept a card.
- Every card starts from the branch of the user. So the app merges that branch into the one of
  the card before every review, and again when another card was accepted. A bot solves the
  conflicts there, at most twice by itself. After a restart, nothing of it goes on without
  a click.
- Not built: several cards at once by themselves, tests below the top of the project, and
  Auto after a restart.
- **History** shows the commits as a graph, with the cards by their titles. It only looks, takes
  no locks, and never reaches another computer. The main branch goes straight down, although an
  accepted card moves it to a commit whose first parent is the work on the card. When that was
  comes from the reflog.

## Stage 5: skills

- [x] **Library:** folders with a `SKILL.md`, written in the app, copied from a folder or from a
      public repository on GitHub. It belongs to the profile and lies in the data of the app.
- [x] **For each bot:** a skill is switched on or off on its page or in the settings of a bot.
- [x] **Nothing by itself:** everything is shown before it is copied, and an update only happens
      after a look at the differences.
- Not built: private repositories, other servers than github.com, and skills for a whole team.

See [below](#how-the-bots-get-their-skills) for how it works.

## Later

- Other coding agents. Each needs an engine that enforces the switches of a bot.
- Starting NobeBot twice should bring up the running copy. For now, events go to
  the copy that was started last.

## Before the first release

- [x] Put the license texts of all libraries that are built in into the installers, see
      [third-party.md](third-party.md). Nothing is released without them.
- [ ] Read the terms of every engine again.
- [ ] Bring the license texts up to date with `npm run licenses -- --rust`, with the version of Rust
      that builds the release.

## Rules for every stage

- Everything runs locally: no telemetry, no accounts, and no reading of API
  keys or `.env` files.
- The code is source-available, under the
  [PolyForm Noncommercial License 1.0.0](../LICENSE). Commercial use needs a
  [commercial license](../COMMERCIAL.md). Artwork stays under
  [assets/LICENSE.md](../assets/LICENSE.md).
- Every bot state is recognizable by its motion, not only by its color.

## What this means for the event receiver

- It tracks every agent session separately, so the panel can later show many
  bots at once. The dock shows one bot for all that are not in the panel.
- Events say which tool and session they come from. They do not say which bot
  they belong to: assigning sessions to bots is the app's job, and it will be
  designed together with the panel.
- Events carry no file paths, commands, prompts or file contents. The panel needs
  more than that, so it does not use events. See below.

## How the panel talks to Antigravity

Tested with `agy` 1.6.3. The app works only with version 1.

- The protocol is the same, but the rules about permissions are read from a
  settings file when the program starts. So every bot has a process of its own,
  with `--cli_dir_name` and a file in that folder. Bots with the same permissions
  share the folder, such as `nobebot-read`. Signing in is shared with the user's
  `agy`, the user's own rules are not.
- The folder has to be inside `~/.gemini/antigravity-cli`. With any other path,
  Antigravity ignores the rules without saying so.
- `deny` rules keep a bot from reading, changing files or running commands.
  They also hold for subagents, whose questions arrive in the same session.
- If a bot still does something that the rules forbid, or runs a command that
  nobody has allowed, the app ends the process and says so. See
  [below](#who-enforces-the-permissions).
- The mode `default` of Antigravity does not ask before changing files in the project. The app
  sets it for every session, whatever the user has chosen elsewhere.
- The hooks, plugins and MCP servers of a project run without any question, and no
  setting prevents that. See below.
- A turn ends only when its subagents are done, and cancelling it ends their
  commands as well.
- Not tested, because it needs an account: going on with a conversation after a restart,
  which the program offers as `session/resume`, and `/compact`. It cannot delete
  conversations through the protocol. `agy conversations clean` might, but nobody has
  tried what else it deletes, so the app does not use it.

## How the panel talks to Claude Code

Tested with `claude` 2.1.357. The app works with version 2 from 2.1.248 on.

- It does not speak the Agent Client Protocol. The app runs `claude --print` with JSON
  lines in both directions, and `src-tauri/src/agent/claude` translates.
- Every turn is a process of its own that goes on with the conversation of the last one.
  So the rules are given again every time, and a bot that waits needs no process.
- `--restricted` leaves out the settings of the user and of the project, and keeps the
  tools for files in the folder. `--tools` offers only what is switched on, and `deny`
  rules forbid the rest. They are needed as well: without `Read` in them, `@file` in a
  message shows the file to a bot that may not read.
- An `ask` rule for `Bash` makes it ask about every command. Without it, it runs what it
  takes for harmless. It asks before every edit too, so undoing is exact.
- The questions arrive with `--permission-prompt-tool stdio`, like in Anthropic's own SDK.
  The documentation of the program does not mention this value. If it does not work,
  nothing is allowed: without an answer, or with one that makes no sense, the tool does
  not run.
- `.env` files and keys are forbidden and not only asked about, because a search in the folder
  shows them without a question. Such a rule has no exceptions, so it includes
  `.env.example`.
- When a turn starts, Claude Code says which tools and which mode it has. If that is not
  what the app wanted, the app ends it before anything happens.
- A command always starts in the project folder, so the app knows where it runs.
- **Stop** interrupts the turn, which ends its commands as well. Killing the process does
  not, so the app always interrupts first, also when it quits.
- `--disable-slash-commands` makes everything that begins with a slash a text for the
  model. Only the turn for `/compact` runs without it, with the same rules. The line
  `compact_boundary` says that it has worked.
- An unknown conversation is only reported in the first turn, after which the app starts
  a new one. Claude Code deletes old ones by itself.
- The list of models comes from the answer to `initialize`, which is not documented
  either. Without it, there is only the default model. It uses nothing of the limits.
- `cargo test real_claude -- --ignored` checks all of this with the installed program and
  a small server in place of the model. It needs no account. Run it before a new version
  is trusted.

## How the panel talks to Codex

Tested with `codex` 0.180.0 on Linux. The app works with version 0 from there on.
`src-tauri/src/agent/codex` translates between `codex exec --json` and the panel.

- Every turn is a process of its own, `codex exec … -` or `codex exec … resume <id> -`. The
  message goes in on the standard input, so other programs do not see it in the options.
- The name of a conversation is only known after it has begun. Until then, the app uses one
  of its own that starts with `new-`.
- `--ignore-user-config` and `--ignore-rules` leave out the settings of the user, so nothing
  in them can widen the permissions. The model that the user has set comes from
  `codex doctor --json`, and the others from `codex debug models`.
- `--json` has no single words, only whole messages. Commands and changed files are reported.
- A used up limit is one request and one error. The app recognizes it by its words, and does
  not try again. `features.unbounded_connection_retries=false` keeps Codex from waiting for
  the network for ever.
- **Stop** sends the signal of Ctrl+C, and Codex ends its commands. On Windows, the app
  ends the process, which was not tested.
- `cargo test codex` uses a script in place of Codex. `cargo test real_codex -- --ignored`
  uses the installed program and a small server in place of the model. It needs no account
  and uses no limits. Run it before a new version is trusted.

### Codex: permissions

`codex exec` cannot ask the user, so the app sets `approval_policy="never"` and gives it a
permission profile of its own for every turn, see `sandbox.rs`. Codex enforces it with
the sandbox of the system. Where nothing fits, the stricter one counts:

- There is no way to change files without commands, or the other way round. So a bot
  gets write access only if it may read, change files and run commands. Otherwise it only reads.
- Without the switch for reading, it does not see the project at all.
- Secrets, the network and all other folders are closed, because nobody can be asked. Only what
  a build needs outside of the project, such as `~/.cargo/registry`, can be read.
- `.git` and the files in `consent::PROTECTED` can be read, but not changed. The app looks for
  them before the turn. If a bot makes a new one, the chat says so, but only afterwards.
- Deleting files and unknown commands cannot be told from other work, so they happen in the
  project folder without a question. Before a bot starts, the app keeps a copy for undoing, as with
  the others.
- `:danger-full-access` is only for bots with all three switches, and only if the user
  never wants to be asked, in general or in this folder. If there are folders with **No
  access** or **Read only**, it is a profile that opens everything but these.
- The rules of a running turn cannot change. If they get stricter, the app ends the turn.
- Codex leaves empty folders such as `.agents` and `.codex` behind. The app removes
  those that were not there before, if they are empty.

## How the panel talks to OpenCode

- The app starts `opencode acp` and speaks the
  [Agent Client Protocol](https://agentclientprotocol.com) with it over standard
  input and output. There is no port, and the app never sees any credentials.
- The rules about permissions are passed in an environment variable. They apply
  only to this process, and nothing is written to the user's project or
  settings.
- Everyone in the team is an agent of their own, with their own rules and their
  own session in the same process. The app refuses to work with anything but
  OpenCode 2, because others do not know these rules.
- The app passes tasks and reports on. The boss ends an answer with a line such
  as `NEXT tester: run all tests`. The app starts the next turn, counts the
  tasks, and tells the boss when it has to stop.
- The rules of the team are fixed when the process starts. So a new, renamed or
  removed bot, or another role, ends it, and the sessions are opened again in a
  new one. The boss hears about the change with the next message. A bot with
  another role or engine starts with a new session.
- The subagents of OpenCode are not used. They work in the background, their
  steps are not reported, and cancelling the boss does not stop them.
- For the same reason nobody may start sessions or automations. The code tool of
  OpenCode could otherwise start an agent that runs commands without asking.
  Tools that the app does not know need a permission.
- Permanent permissions belong to OpenCode. The app keeps no copy. It lists and
  removes them with `opencode api`, which starts a private server for a moment.
- What the agent writes is untrusted. It is never shown as HTML, and no links or
  images in it are opened or loaded.
- Only a session knows the efforts of a model, and only while it uses this model. For
  the list, the app opens a session, chooses one model after the other, goes back to
  the first one and deletes the session. That takes about a second for ten models.
  Without the last two steps, OpenCode would begin the next session in this folder
  with the last model of the list.
- The effort is an option of the session, `effort` here and `thought_level` in
  Antigravity. It is set after the model, because it depends on it.
- OpenCode takes a prompt that begins with a slash for one of its commands, such as
  `/goal`. So the app puts a note in front of such messages.
- `/compact` answers `end_turn` even if it has failed. Whether it has worked is in the
  `opencode/compaction` part of a `session_info_update`.
- `session/resume` goes on with a conversation after a restart, and `session/delete`
  deletes it together with its tab.
- The panel and the plugin report the same hashed identifiers, so a session that
  both of them see counts once.

## How the bots get their skills

Checked on 2026-12-27 in the documentation of the engines. All four know skills, but each looks for
them in folders of its own, and none of these fits:

| Engine | Where it looks | Only certain ones for one bot? |
| --- | --- | --- |
| Claude Code | `~/.claude/skills`, `.claude/skills`, plugins, folders from `--add-dir` | Yes, but a skill can bring permissions (`allowed-tools`), hooks and commands that run while it is loaded |
| Codex | `~/.agents/skills`, `.agents/skills`, `/etc/codex/skills`, its own | Not with `codex exec`. Folders for one session need the app server |
| OpenCode | Its own folders, and those of Claude Code and `.agents` | By name, but the files have to lie in one of the folders |
| Antigravity | `.agents/skills` and folders in the home folder | No, and it cannot be switched off |

The app must not write into the settings of the user or into the project. So it does not use these
mechanisms, and switches them off where that is possible: with `--disable-slash-commands`, with
`skills.include_instructions=false` and `skills.bundled.enabled=false`, and with `skill: deny`.
Instead it tells the bot about its skills in the message, in the same words for everybody:

- Whoever can open files gets the name, the description and the path of `SKILL.md`, and reads the rest
  when it is needed. Claude Code gets the folder with `--add-dir`, Codex as an entry for reading in its
  sandbox, and OpenCode asks the app, which lets it pass.
- Everybody else gets the text of `SKILL.md`: at most 24,000 characters for one skill and 60,000
  together. That is Antigravity, for which no way to open one more folder for one session was tested,
  and bots that may not read.
- The list comes again when something has changed, with every task from the boss, and after a compaction.

A skill gives no permissions. Reading its files passes without a question only for the bots that have
it and may read. The app refuses changes to the library, also with **Never ask**. Scripts go the same
way as every command. With **Never ask**, a command could still change the files where the app does not
see it. So the app compares all of them with their checksums before every message, and if one is
different, no bot gets the skill until the user has accepted it.

`src-tauri/src/skills` keeps the library. `format.rs` decides what a skill may contain, for every way
to get there. `github.rs` asks for the commit first and then downloads the archive of exactly this commit,
without an account and without following redirects. It never unpacks the archive to the disk: only
the files that have passed the checks are written.

## How programs get installed

New programs come from the installers of their publishers, updates from our own list.

**Installing**

- `src-tauri/src/install/recipe.rs` has one command for every engine and system, word for word
  from the documentation: [Claude Code](https://code.claude.com/docs/en/setup),
  [Codex](https://learn.chatgpt.com/docs/codex/cli),
  [Antigravity](https://antigravity.google/docs/getting-started/?tab=cli) and
  [OpenCode](https://opencode.ai/docs/). Compared on 2026-12-28. Compare them again before a
  release.
- OpenCode is the exception on Windows. Its documentation offers an archive there and no script,
  so the lines that download and unpack it are our own.
- The commands are constants. The page only says which engine, so nothing from a bot, a project
  or a skill gets into them, and the dock may not call them at all.
- The app trusts the script of the publisher, just like someone who pastes the command into a
  terminal. It checks no checksum of its own, so a server that was taken over could bring
  another file. That is the price for the official way and the newest version, and the reason
  why the window shows the command and the servers first.
- The script has no input and no terminal, so `sudo` cannot ask for a password. It runs in a
  group of its own, and all of it ends when the user cancels or the app exits.
- `CODEX_NON_INTERACTIVE` keeps the installer of Codex from asking. Variables that would lead
  an installer to another version, folder or registry are removed.
- `real_scripts` in `src-tauri/src/install/script_tests.rs` runs the real installers. It belongs
  into an empty home folder, because they change the settings of the shell.

**Signing in**

- The app opens a terminal with the unchanged program, and that is all. It gets no output of it.
  On Linux and macOS the terminal gets a script that first deletes itself. If the script is
  still there after a while, no terminal has run it, and the user gets the command to copy.
- `claude` and `agy` are started without arguments, because they ask how to sign in.
  `claude auth login` and `agy login` pick a way.
- The state only comes from the exit codes of `claude auth status`, `codex login status` and
  `agy login --status`. `opencode auth list` is not used: it starts a server that stays, and
  shows no state for the free models.

**Updating**

- `src-tauri/src/install/tested.json` has one version of every engine, with the addresses,
  sizes and checksums of its files. An update uses nothing else, and asks no server
  what is new. So a server that was taken over cannot bring another file.
- `node scripts/tested-versions.ts claude=… opencode=… antigravity=… codex=…` writes the list. It
  stops unless Anthropic has signed the manifest of Claude Code, and npm its packages.
  Google signs no list for Antigravity, and offers only the newest version there. The
  checksum is the one that Google showed when the list was made.
- For a new version: install it, run the tests with the real programs, such as
  `cargo test real_claude -- --ignored`, try all engines in the panel, and only then
  write the list and commit it.
- Claude Code: the app checks the file, runs its own `install` command, and then compares
  the installed file with the list again. This is what the official script does, except
  that the script does not look at the signature.
- OpenCode and Antigravity: the app takes the program out of the archive and puts it where
  the official scripts do. It does not run `agy install`, which changes the settings of
  the shell. The package of OpenCode 2 is `@opencode/cli`. `opencode-ai` is version 1.
- Windows and macOS are asked whether Anthropic or Google has signed the program.
- npm: only if the program belongs to a global package in a folder that the user may
  write to. The app compares the checksums that npm has with the list, and then runs
  `npm install --global` with the exact version and the official registry. npm checks
  what it downloads. `--allow-scripts` is needed since npm 12, because a script of the
  package puts the program in its place.
- Codex: the list only has the tested version, so the app does not update it.
- Everything else belongs to the user, and gets neither replaced nor a second copy.
- Redirects are not followed, and connections without encryption are refused.
- These tests download the real programs. Give them folders of their own:
  `real_install` and `real_update_with_npm` in `src-tauri/src/install/work_tests.rs`.

## How NobeBot updates itself

With the [updater plugin of Tauri](https://v2.tauri.app/plugin/updater/), only from
`src-tauri/src/update.rs`. The pages have no permission for the commands of the plugin.

- **Where from:** `latest.json` of the latest release of nobebot/nobebot. GitHub leaves out drafts
  and pre-releases there. `https_only` also holds for the server that GitHub leads to.
- **What is trusted:** only the signature. `latest.json` itself is not signed, so somebody who could
  change it could name an old file as a new version. `requireSignedVersion` prevents that, because
  the signature contains the version. The list of changes is only shown as text.
- **When:** after the start, and when a day has passed. A thread looks at the clock every hour,
  because a sleeping computer does not count the hours. Without a connection, it tries again after
  an hour. A build without an installer never looks on its own.
- **Never while a bot works:** the download ends when somebody begins to work. Before the new file is
  put in place, `Panel::while_resting` asks the teams themselves whether they rest. They then save
  everything and wait, so nobody can begin in between. If the update fails, they just go on.
- **Which copies:** the AppImage and the installer for Windows, by the mark that Tauri puts into the
  program. The plugin could also install a `.deb`, but it would ask for the password of the
  administrator, and the file belongs to the package manager. So there is only a link.
- **Data:** it is in the folders of the user and not next to the program. The new version reads what
  the old one has saved, so what is saved may only change in a way that this works.
- **The key:** `sign` in `.github/workflows/release.yml` is the only job that gets it. It runs no
  build and no install scripts, so the libraries that are built in never see the key. See
  [releasing.md](releasing.md).
- **Tests:** `src-tauri/src/update_tests.rs` makes a new key every time, and has a server that sends
  the right file, wrong signatures, half a file or nothing.

## Who enforces the permissions

Every bot can read, change files and run commands, or not. This comes from its
role, or from the switches of a custom role, and never from what the bot reads.

1. The engine gets rules for it, and does not offer or refuses the tools.
2. If the engine still asks for something that is switched off, the app refuses
   and does not bother the user.
3. If a bot has done it anyway, the app ends the process and says so. This is
   only possible afterwards, because the engines report what they have done.

Then come the folders. `Trust` in `src-tauri/src/panel/folder.rs` knows what the user has
decided about each of them, and answers for every place where a team starts, a card begins, or a
question arrives. **Read only** takes the switches for changing files and for commands away from
everybody, so the engine does not even offer the tools. With **No access**, no engine starts. Both are
looked at before the switch to never ask, and an unknown value in the file counts as **No access**.
What passes without a question is decided in `consent.rs`, which only lets through what it
understands. Its tests contain the ways around it that are known.

A permanent permission does not widen this. Tested with OpenCode 2.6.7: a bot that
cannot run commands is not offered the tool for it, even after another bot was
allowed to run the same command for good.

The last two depend on the kind of tool that the engine reports. For tools of an
unknown kind there are only the rules of the engine: they are off unless a bot can
both change files and run commands, and then it has to ask.

## Undoing what the bots did

The app remembers every change of a bot with the file before and after it, in
memory and by message. Changes of the user are not remembered. They show, because
a file is then not as a bot has left it.

- OpenCode has to ask before every edit. Nobody sees these questions, unless they
  are about secrets, files that run programs, or other folders: the app reads the
  file and allows the edit at once. So the version before is exact. Tested with
  OpenCode 2.6.7, also for edits inside its code tool.
- A command can change anything. The app looks at the whole folder, then lets the
  command start, and looks again afterwards. Changes that the user makes meanwhile
  cannot be told apart, so the question before undoing names the command.
- Claude Code asks before every edit too, and is treated in the same way.
- Antigravity does not ask before edits. The app only knows the folder as it was a
  moment ago, and treats its edits like commands.
- A file is only deleted if it certainly was not there before. What git ignores,
  what tools have made, links, and big folders that were not read completely do not
  count as "not there". Neither does a name that only differs in capital letters.
- Between the question and the answer, a file may change again. So it is compared
  once more, and then stays. Nothing is written through links.
- The bots hear about it with their next message, because they would otherwise
  rely on files that are gone.

## Projects that run programs

Before anybody works in a folder, the user has to say that they trust it. The app
remembers that by the real path, so another folder in its place is asked about again.
Removing the folder from the list forgets it.

OpenCode and Antigravity run some files of a project without asking. Claude Code and Codex do
not, because they start without them. The app looks for them
before every turn, lists them, and does not start an engine there until the user
trusts them. Tested with OpenCode 2.6.7 and `agy` 1.6.3.

- OpenCode loads `.opencode/plugins` and `.opencode/plugin`, and reads
  `opencode.json` and `opencode.jsonc` in the folder and in `.opencode`. It does
  that in all parent folders, even outside of the repository.
- Plugins, MCP servers, formatters and provider packages in these settings run
  without a question. Names can be written with escapes, and values can come from
  other files, so the app does not search for certain words. Only settings with
  nothing but known harmless keys are left out.
- A project cannot loosen the rules for the team: its own rules and agents with
  the same names do not replace ours.
- Even `opencode models` loads the plugins. For a project that is not trusted, the
  list of models is made in the home folder. `opencode api` does not load them.
- Our own plugin is trusted if everything that is loaded is the same as in this
  version of the app. The content is compared, never the name.

## Open questions

- How are sessions outside the panel assigned to bots: by project, by agent
  name, or by hand?
- Can an agent move cards? For now, the boss only proposes them, and the user adds them.
