# Using NobeBot

Everything that NobeBot does, in detail. For a short overview, see the [README](../README.md).

NobeBot is mostly tested on Linux, and the version for Windows is a beta. What is said here about
macOS is how it is built to work there, and nobody has confirmed it yet.

## Connecting OpenCode

See the [plugin for OpenCode 2](../plugins/opencode/README.md).

## Using the panel

NobeBot starts with the panel. Choose a folder, and write what you want to
build.

- The panel needs OpenCode 2, signed in to a model or using a free one. It does
  not need the plugin. Bots can also play with [Antigravity](#antigravity) and
  [Codex](#codex), and with [Claude Code](#claude-code) as an experiment.
- Between the [bar](#the-board) on the left and the chat there is a strip with your bots. It
  opens when the mouse gets to it, or the Tab key, and the chat makes room for it.
  **Keep the panel expanded** under **Appearance** in the settings keeps it open next to
  the chat.
- A new folder needs your consent first. NobeBot shows its path and what the bots
  will be able to do there, and **Cancel** is the default. Until you agree, no engine
  starts in it. If the settings of the repository, such as `.git/config`, tell git to run
  programs, NobeBot lists those settings as well.
- The folder button above the chat opens the list of your folders, with a search field.
  **Other folder…** lets you look for a new one, in the window of the system. If you prefer
  the one of NobeBot, choose **In the app** under **Behavior** in the settings. The settings
  also remove a folder from the list, and forget that you trust it. That never touches the
  files.
- **+** next to the message [adds files](#files-in-messages) to it.
- A team can have several [tabs](#tabs), each with its own folder and conversation.
- Type `/` in the message field to see the [commands](#commands).
- You can have several teams, each with its own bots and tabs.
  Create one with **+** above the list of bots. The pencil next to it renames or
  removes the team that you see. Removing a team never touches the files in its
  folder.
- **Describe what you need** in the window for a new team lets a model
  [propose one](#a-team-from-a-description).
- Tabs work at the same time, also those of different teams, if their folders are
  different and neither lies inside the other. Otherwise the second one waits,
  because nobody could tell who has changed what. The panel tells you when another
  tab needs you.
- **Add bot** adds a builder, a tester, a reviewer or a graphic designer. A team
  has one boss and any number of other bots, and several can have the same role.
- With **Custom role** you write down yourself what a bot does, and switch on what
  it may do: read, edit files and run commands. At first it can only read. The app
  enforces the switches, whatever the description says. It passes them to the
  engine as rules, refuses requests that they do not allow without asking you, and
  stops a bot that gets around them.
- **Whole team** at the top of the list is the team chat. Give the team its tasks
  there. A card shows who works on it, who is done and who gave no report. Click a
  bot in the card to see its task from the boss and everything that it answered.
- Click a bot to write to it alone, in a chat of its own. Nobody else works on it,
  and the boss hands out nothing in its own chat. If you talk to a bot this way,
  the boss is told so with your next message to the team, but not what was said.
- A bot has one memory for both chats. **Clear conversation** in the menu of the tab
  clears all of it in the chat of a bot, after a warning. In the team chat it clears the memory of the boss and of
  those bots that you have not written to alone.
- Only one bot of a tab works at a time, in whichever chat. You can look at the others
  meanwhile and start to write there, but not send yet. Questions appear in the
  chat where the work began. The list shows what every bot is doing and
  what it said last. A small square marks chats that need you or have a new
  answer.
- **Steps** on the right shows what the bots do. **Changes** lists the files that
  are different since the start of the chat with the team, and a click shows the
  lines. It compares the folder, so it also works without git and shows your own
  edits. Of files that may contain passwords or keys, such as `.env`, it only says
  that they have changed. Files that git ignores are left out otherwise. The arrow
  folds this side of the window.
- **Undo the last task** in **Changes** takes back what the bots did for your last
  message that changed something, and then the one before. **Undo what bots did**
  in the view of a file does it for that file. NobeBot shows what will happen and
  asks first. Your own changes stay: if you have changed a file after the bots, it
  is left out, and for a single file you decide. This works without git as well.
  - While a command runs, your edits cannot be told apart from what it does. Such
    files are marked in the question. With Antigravity, this is so for all edits.
  - Files with secrets, files over 512 KB, and files for which there was no room in
    memory cannot come back, and the panel says so.
  - Only files in the project folder are undone. Commits, installed programs and
    files that git ignores stay.
  - It is no backup: clearing the conversation, deleting the tab or quitting NobeBot
    ends it.
- The pencil that appears when you point at a bot changes its look, name, role,
  description and model, or removes it.
  There are eight shapes, such as a circle, a cloud or a drop, and 18 colors.
  Their eyes and the way they move show what they are doing.
- The description says what an agent should help with. A role of your own needs one.
  For a ready-made role it comes on top, and it never changes what the bot may do.
- **Write it for me** next to the role turns your few words and the name of the bot into a
  concrete role, in the same language. It uses the model of the bot, without tools and without
  access to files. You can cancel it and bring your words back, and nothing is saved before
  you press **Save**. Antigravity and Codex cannot work without tools, so their bots do not have it.
- **Model** opens a list with the providers on the left. The models and the levels of
  **Effort** come from the provider, and models without such levels do not show it.
  To read them, NobeBot opens a session in OpenCode and deletes it right away.
- A team works on it, one bot at a time. The boss plans and hands out tasks, the
  builder writes, the graphic designer takes care of how it looks, the tester
  tries it out, and the reviewer reads the changes. For a simple question the
  boss may answer alone.
- The boss can hand out up to 8 tasks for one message from you, and send work
  back at most twice after tests or a review. Then it says what is left and asks
  you how to go on. The panel counts both.
- Of the ready-made roles, only builders and graphic designers can change files,
  and they do so in the chosen folder without asking. They and the testers can
  run commands. [Permissions](#permissions) says what they ask about. A command can
  also read or change files.
- Other tools that you have added to OpenCode are only for bots that can both
  change files and run commands, and they ask before using them.
- **Stop** ends the work of the whole team.
- A team needs more of your model's usage than one agent. Each bot has its own
  conversation, so a chat can show up as one session for each of them in OpenCode.
- The questions also replace `deny` rules for commands and for other folders in
  your OpenCode settings. Use OpenCode's
  [policies](https://opencode.ai/docs/permissions/) for things that must never
  happen.
- Builders and graphic designers can remove worktrees that OpenCode itself has made
  for the project without a question, because OpenCode offers no rule for it.
- OpenCode and Antigravity run some files of a project without asking: plugins,
  hooks, and settings with MCP servers, formatters or plugins. If there are any in
  the folder or above it, the panel shows them before an engine starts there, and
  waits until you say that you trust the project. It asks again after every start.
  An unchanged copy of NobeBot's own plugin for OpenCode is trusted. If the panel
  asks about it, the copy is changed or from another version, so copy it again.
- The panel warns you when the folder is not in a git repository, because the
  changes are then hard to undo once NobeBot is closed. Even with git, commit your
  own work first.
- Minimizing the panel does not stop the agent, and neither does closing it while the
  [dock](#using-the-dock) is on. The panel comes back when somebody in the team needs
  your permission.

- Every window inside the panel closes with its button, with a click beside it, or with Esc.
  Whoever works goes on, and closing never agrees to anything. If you have typed something that
  is not saved yet, NobeBot asks first.

### A team from a description

Press **+** above the list of bots, then **Describe what you need**. Write your goal, and
choose the model that puts the team together. It proposes a boss and usually one to three
other bots, each with a name, a role, a model and one sentence about what it is there for.

- Nothing is created before you press **Create team**. Until then you can change or remove
  bots, or write what is wrong, such as “add a tester”. The model then proposes the whole team
  again, starting from what you have left.
- The models are only those that you have in the providers that are switched on, and harder
  roles get stronger ones. If the answer names another one, the bot gets the model that puts the
  team together, and the panel says so. With **Everybody on one model** there is nothing to
  choose.
- If you choose a project folder, the model gets the names of its files and what is in the files
  that set up the project, such as `package.json`, `Cargo.toml` or `vite.config.ts`. NobeBot
  reads them itself. Files that look like secrets, such as `.env` or keys, are left out with their
  names, and recognizable keys and passwords in the others are masked. A masked text can still
  contain an unusual secret, so look at what is in these files. The panel says which ones the
  model got. A new folder needs your consent first.
- The model has no tools and works in an empty folder, so it can neither change nor run
  anything. It does not decide about permissions either: the ready-made roles have theirs, and a
  custom role can only read at first.
- Antigravity and Codex cannot work without tools, so they cannot put a team together. The list of models
  says so. Its models can still be proposed for the bots.

### Tabs

- **+** or Ctrl+T opens a new tab in the same folder. Ctrl+Tab goes to the next one,
  and Ctrl+Shift+Tab to the one before. The menu of the tab renames, clears and
  deletes it. With the keyboard: F2 and Delete on the tab.
- In every tab, the bots have a memory of their own. The bots themselves belong to the
  team, so changing one changes it in all tabs, and has to wait until none of them
  works.
- Another folder for a tab with a conversation opens a new tab, because the
  conversation is about the old one.
- The tabs are still there after a restart, unless you turn that off, and the bots go on where they were. This
  works with OpenCode, Codex and Claude Code. Claude Code deletes old conversations by itself,
  and with Antigravity it was not tested yet. If an engine has forgotten a
  conversation, you can still read it, and the tab says that the bot starts anew.
- After a restart, there is nothing to undo any more.
- Every tab is a file that only you can read, in the data folder of NobeBot, such as
  `~/.local/share/io.github.nobebot.nobebot/tabs`. It contains no command output and
  no undo data. Keys and passwords are replaced with `•••`. NobeBot recognizes them by
  how they usually look, so it can miss an unusual one.
- Deleting a tab deletes this file, and what OpenCode and Codex remember of it. Claude Code and
  Antigravity keep their own history. The files of the project stay as they are.

### Files in messages

- The files stay where they are. NobeBot copies nothing into the project or into git, and
  only sends what is in them to the engine of the bot, when you send the message. The
  conversation remembers their paths.
- In the team chat, only the boss gets them. The others get tasks from the boss, without
  the files.
- Text always works. Whether a model reads pictures, PDF files or sound is shown at the
  file before you send it, and you cannot send what it does not take. OpenCode knows this
  about its models. If nobody tells, the panel says so and leaves it to you.
- NobeBot never reads files that may contain passwords or keys, such as `.env`.
- The limits are 10 files in a message, 200 kB for text, 3.7 MB for pictures, 15 MB for
  sound and 20 MB for PDF files.
- Pictures, also SVG files, have a small picture of themselves at the message.
- A click on a file shows it: pictures, sound, videos and plain text. **See a file of the
  folder** in the view **Changes** and the command `/preview` do the same for the files of
  your project. The preview never leaves the folder and never runs anything.
- An SVG file is shown as a picture, and **Picture / Code** changes between that and its
  text. Scripts in it do not run, and it cannot load anything. The models get its text.
- **Open in the system** is only there for files that the system would not run.
- On Linux, sound and videos need the codecs of GStreamer. If they are missing, the
  preview shows the command that installs them. If a file cannot be played, it says so.

### The board

The narrow bar at the left edge is always there. **Chat**, **Board** and **Changes** at its top
lead to the conversation, to the tasks for the folder, and to what has changed in the project. The
strip with the bots is only next to the chat, so change the team there. A number says how many
files are not committed in the folder or belong to a card in progress or review. A dot at **Board** means that something there needs you, and one at **Chat** that a
bot waits for you or has a new answer.

**Changes** in this bar is about the whole project, also if you come from the conversation of a
card:

- what is not committed in your folder. Without git, it is what the conversations there know,
- the cards in progress and in review, with their state and the same numbers as on the board,
- the last ten cards that you have accepted.

A click on a card shows its files below it, and a click on a file its lines. All of it goes on
changing while the bots work. **Changes** on a card leads to the same place.

**History**, at the top of **Changes**, shows the commits of the repo as a graph, the newest first.
It only looks, and never commits, switches a branch or pushes.

- The bright line at the left edge is the main branch. A line that leaves it is another branch, and
  the branch of a card has the title of the card and its state. The label of an accepted card says
  since when it is on the main branch. Git forgets that time after a while.
- A commit that was made for a card shows the bot, any other one its author. A dashed dot is what a
  bot has not put into a commit yet.
- A click shows the files of a commit and their lines, and where the card comes from. A merge shows
  what it has brought to its branch. The arrow keys work as well.
- At the top is your branch, what is not committed, and how many commits it is ahead of and behind
  the remote one. That is as of the last `git fetch`, because NobeBot does not connect to it.
- The list on the right shows everything, only the main branch, or only one card.

With several teams, the list next to the folder changes the team, and **This team / All teams**
says whose cards and changes you see. NobeBot always knows the team of a card. For a changed
file, it only knows which bots have written to it since the start of the app. It says so if it
is not sure, or if nobody it knows has changed the file.

- Every folder has one board, with the columns **Queue**, **In progress**, **Review** and
  **Done**. Add cards yourself with **New card**, or let the boss read the project and split
  a goal with **Split a goal**. Its proposals only get on the board when you add them.
- The first card in the queue is the most important one. Drag cards to change the order, or
  press Alt with the up and down arrows.
- **Files that it changes** on a card is a list of files or folders. The boss fills it in when it
  splits a goal. A card waits as long as another one before it changes the same files, until
  you have accepted that one. Other cards go first in the meantime.
- On a card, you choose who works on it: the whole team or one bot. **Another model for this
  card** changes the model only there.
- **Start** takes the first card. It gets a branch such as `task/3-sign-in`, which begins at
  the last commit of your current branch, and a git worktree in the data folder of NobeBot.
  Your folder stays as it is, also with changes that you have not committed. The bots do not
  see those either. Files that git ignores, such as `node_modules`, are not in a worktree,
  so the bots have to install what they need.
- A card has a conversation of its own, which looks like a tab. The
  [permission of your folder](#what-bots-may-do-in-a-folder) counts there as well, but what you
  have allowed for good there does not. No task starts in a folder with **Read only** or
  **No access**.
- When the bots are done, NobeBot commits what they have changed on the branch of the card.
  Files that look like secrets are left out, and the card lists them. Then it merges what is
  new on your branch into the one of the card, so what you review fits to what you have.
  Your own branch and folder stay as they are. Then come the tests of
  the project: npm, pnpm, yarn, bun, cargo, Go, pytest, Maven, .NET or make, as found at the
  top of the project. They run by themselves if the bots have not changed what defines them, such as
  `package.json`. Otherwise the card waits for your click, unless nobody has to ask there.
- **Accept** merges the branch into yours, on your computer. It needs passed tests, or a
  project without tests, and then the card says so. If your branch has new commits, they go
  to the card first, and the tests run again. NobeBot never pushes and never forces anything.
- When both a card and your branch have changed the same places, the bot of the card puts both
  versions together, in the worktree of the card. That happens before the review, after you
  have accepted another card, and when **Accept** finds a conflict. In the last two cases, the
  card goes back to **In progress** with **Solving a conflict**, one card after the other. Then
  it is in **Review** again, and you decide about the result. The bot asks for the same
  permissions as always.
- After two tries that leave two versions in a file, or tests that fail, the card shows what
  is wrong, with **Try again**. If you have made commits yourself, a card that does not fit any
  more has the button **Solve the conflict**.
- In the conversation of a card, **Changes** on the right shows everything since its branch has left yours:
  commits, and what is not committed yet. The numbers are the same as on the board.
- When you have accepted a card, its worktree is gone. You can still read the conversation, and
  **Changes** shows what the card has brought to your branch. Nobody can go on there, so add
  a new card if something is missing.
- **Reject** sends a card back to the end of the queue, with what you want to have changed.
  The branch and the conversation stay.
- The trash can on a card removes the card, its conversation and its worktree after a
  question. The branch only goes with it if you switch that on.
- **Auto** takes one card after the other, also at night, as long as NobeBot is running.
  It waits while a bot or the tests need you, or when all cards in the queue change files of
  cards that you have not accepted yet. It turns off at an error, at a used up limit
  and when tests fail. After a restart it is off. When you come back, the board shows what
  has happened.
- A folder without git needs a repository first. NobeBot asks before it runs `git init` and
  makes a first commit. Without it, no card starts.

### Skills

A skill is a folder with a `SKILL.md` file: instructions for one kind of work, sometimes with
scripts and other files. The book in the bar on the left opens the library with your skills. It
belongs to your [profile](#profiles).

- **Add a skill** has three ways: write your own, choose a folder on your disk, or paste the link
  to a public repository on GitHub and choose from the skills in it. NobeBot brings no skills
  itself.
- Before anything from a folder or from GitHub is installed, you see the text of `SKILL.md`, all
  files, the license and the exact commit. Scripts are marked. Installing only copies the
  files and runs nothing.
- Links to other files, paths out of the folder, files over 1 MiB and skills over 8 MiB or with
  more than 300 files are refused.
- The library has a copy, so you can edit it, and the original stays as it is. **Look for an update**
  compares the copy with where it comes from and shows the differences. Nothing changes until you
  click **Update**, and nothing is looked for on its own.
- If something else changes the files of a skill, no bot gets it until you have looked at it.

**Which bot has which skill** you choose on the page of a skill, or in the settings of a bot. A bot
only gets its own, and the boss knows the names of the others' skills. NobeBot tells the bot about
them in the message, in the same way for every engine, and switches off the skills that the engines
would load on their own:

| | What a bot gets |
| --- | --- |
| Claude Code, Codex and OpenCode | The name, the description and the path. It opens the files when it needs them. |
| Antigravity, and every bot that may not read files | Only the text of `SKILL.md`, and nothing if that has more than 24,000 characters. |

Antigravity also loads the skills in the project and in your home folder. NobeBot cannot switch that
off, and says so where you choose the bots.

A skill never gives a bot more than it may do anyway. What it says about permissions, such as
`allowed-tools`, is ignored, and its scripts are [commands like all others](#permissions). It is
still text that a bot follows, so read it before you install it.

### Commands

NobeBot carries them out itself, and the bots do not see them. The Polish and the
English names always work, also without Polish letters. Arrows choose from the list,
Tab completes, Enter runs, Esc closes it.

| Command | What it does |
| --- | --- |
| `/new`, `/nowa` | Opens a new tab in the same folder. |
| `/clear`, `/wyczyść` | Clears this conversation and the memory of the bot, after a question. |
| `/compact`, `/kompaktuj` | Shortens the memory of the bot to a summary. |
| `/stop` | Stops the work in this tab. |
| `/undo`, `/cofnij` | Undoes the last task, after a question. |
| `/changes`, `/zmiany` | Shows what has changed in the files. |
| `/preview`, `/podgląd` | Shows a file of the folder. |
| `/model` | Chooses the model of the bot that you write to. In the team chat, that is the boss. |
| `/folder` | Shows the list of folders. |
| `/rename`, `/nazwa` | Renames the tab. |
| `/settings`, `/ustawienia` | Opens the settings. |
| `/help`, `/pomoc` | Shows all commands and shortcuts. |

- A message with a path such as `/home/me/file` is sent as usual. To send a text that
  looks like a command, begin with a space.
- `/compact` uses some of the limit of your model. The panel says so if the engine did
  not do it. Antigravity does not confirm it, and it was not tested there yet.
  Codex cannot do it on request, and shortens long conversations by itself.

### Settings

**Settings** at the bottom of the bar on the left takes the whole window. The arrow at
the top or Esc leads to the conversation, which is as you have left it. Every change is
saved at once. There is a search for all settings, and three groups of them:

**App**

- **General:** the language, Polish or English. At first it is the one of your system.
  Nothing that you have written gets lost when you change it. Then which key sends a
  message, Enter or Ctrl+Enter, and whether the tabs of the last time open at the start.
  If not, nothing of them is lost, and you can open them later. **Clear history** deletes
  all conversations and tabs of the profile, also the closed ones, after a question. It
  does not work while bots are busy. Files, bots, settings and statistics stay. Claude Code
  and Antigravity keep records of their own, which NobeBot does not delete.
- **Appearance:** the size of the texts, less animation, and whether you see the steps of
  the bots. Less animation is also on while your system asks for it. The bots then only
  show with their eyes what they are doing.
  **Motion blur** is off at first. It blurs bots, menus, panels and the dock while they
  move, and never what stands still.
- **Keyboard:** all shortcuts.

**Agents**

- **Work and permissions:** the model that new bots and new teams start with,
  [**Never ask**](#never-ask), the permanent permissions, and your folders, with
  [what the bots may do there](#what-bots-may-do-in-a-folder) and a shield for those that
  you trust. Below is what the engines cannot do.
- **Providers:** which ones are installed, and a switch for each. A bot does not start to
  work with one that is switched off. Claude Code is an experiment, so it is off until you
  agree to a warning. See
  [below](#installing-the-providers) for installing and updating them.
- **Dock:** the bots [on your desktop](#using-the-dock). Whether it is there, at which edge
  of the screen, how big, and whether it hides when you do not use it.

**This computer**

- **Behavior:** whether NobeBot starts when you sign in, whether the computer stays awake
  while bots work, and whether NobeBot asks before it quits in the middle of their work.
  The screen may still go dark, and the computer may sleep while a bot only waits for you.
- **Notifications** of the system, when a bot asks, waits for permission, has finished or
  has failed, and a short sound with them. They only come while you are not looking at the
  panel. They name the bot and the folder, but nothing of what was said.
- **About:** the version, for reports about a problem, [updates](#updates), the licenses, and this
  repository.

- **Your profile,** below the others: see the next section.

### Profiles

You can have several profiles, for example for work and for your own projects. The picture
at the very bottom left shows which one you are using, in the panel and in the settings.
Click it to change the profile or to switch to another one.

- Every profile has its own conversations, tabs, teams, settings, trusted folders and
  statistics. The providers and their sign-ins are the same for all. NobeBot does not
  touch them.
- What you had before there were profiles is in the first one. Its files are where they
  have always been. Those of the others are in `profiles`, next to them.
- A profile has a name, and a pixel avatar or a picture. NobeBot only keeps a small copy
  of the picture, without the place, the date and other data in the file.
- You can switch when no bot is working and nothing is being installed.
- Profiles are for order, not for protection. They have no password, so anybody who uses
  your account on the computer can open all of them.
- Deleting a profile deletes its conversations for good, but no files in your folders.

The **statistics** show your messages, the days on which you have written, and the model
and the bot that you use most. They begin with the first version that counts. Everything is
counted on your computer, and NobeBot sends none of it anywhere.

Below them is what every engine says about the **tokens** it has used: input, what was read
from the cache and written to it, and output. Antigravity says it since version 1.5.15.

### Installing the providers

At the first start, NobeBot shows the providers and which of them are installed. All bots begin
with the one that is ready, and you choose if there are several. You can skip this window. As
long as the bots have nothing to work with, the chat says so and leads back to it. You also
find the providers in the settings, under **Model providers**.

- Not sure which one to take? OpenCode has free models that work without an account.
- Every provider is one line, with the next step on the right: **Install** if it is not there,
  **Sign in** if it has no account yet, and otherwise its version and the switch. Point at the
  line for the place of the program and what else there is to know. The arrows in a circle look
  again what is installed.
- **Do it yourself** has the same commands to copy, for those who would rather use their own
  terminal.

**Installing**

- NobeBot runs the command from the documentation of the publisher, and installs the newest
  version. Before it starts, you see the command, the servers, the place and the page with the
  documentation. Nothing happens before you agree.
- The script belongs to the publisher, and NobeBot does not check what is in it. It runs with
  your own account, and is never started as an administrator. It may add the folder of the
  program to the settings of your terminal, such as `~/.bashrc`.
- You see how far it is, and can cancel it. What is half finished is then removed. If something
  goes wrong, you see why, what the installer wrote, and **Try again**.
- NobeBot finds the new program at once, also when your terminal does not know it yet.
- The publisher of OpenCode has no script for Windows. NobeBot downloads its official archive
  there, and unpacks it to `%USERPROFILE%\.opencode\bin`.

**Signing in**

- **Sign in** opens your terminal with the program in it: `claude`, `codex login`, `agy` or
  `opencode auth login`. The program itself asks for everything. NobeBot does not see what you
  type there, and never opens the files with your sign-in. If it finds no terminal, you get the
  command to copy.
- When you come back to the window, NobeBot looks again by itself. It only asks the programs
  whether you are signed in: `claude auth status`, `codex login status` and
  `agy login --status`. Antigravity answers since version 1.5.28.
- OpenCode does not say it, and neither does an older Antigravity. Then the button stays, next
  to the switch. The free models of OpenCode work without signing in.
- `codex login` opens the sign-in of ChatGPT. For an API key or a computer without a browser,
  use `codex login --with-api-key` or `codex login --device-auth` in your own terminal. NobeBot
  notices that as well.

**Updating**

- The arrow for updating is there if a program is older than the version that NobeBot was
  tested with, and leads to that version. A newer one stays, and the hint says that nobody has
  tried it here.
- You see where the file comes from, how big it is, where it goes and how it is checked. NobeBot
  has a list of checksums and uses no other files. On Windows and macOS, the signatures of
  Anthropic and Google are checked as well. Google does not sign the checksums of Antigravity,
  so on Linux there is only the checksum.
- A program that you have installed with npm, for example under nvm, is updated by npm.
  If it came in another way, such as Homebrew or a package of your system, or if npm
  needs an administrator, update it yourself. The same goes for Codex.
- Claude Code and Antigravity can update themselves in the background, also to versions
  that NobeBot was not tested with.

- To see the window for the first start again, start NobeBot with `--first-start`. It
  then neither reads nor changes your teams and settings, but it does install programs
  if you tell it to.

### Permissions

The bots work in your project on their own, and ask you about what could go wrong. What is
switched off for a bot stays off, whatever else you choose: nothing here gives a role more than
it has. The rules are fixed and part of the app, so no model decides.

**Without asking,** in the project folder:

- They read files, search in them, and create and change them.
- They run the usual tests, builds, checks and formatters, such as `npm test`, `cargo build`,
  `make test`, `eslint` or `prettier --write`.
- They run commands that only show something, such as `ls`, `cat`, `grep`, `git status` and
  `git diff`, and `mkdir`, `touch`, `cp` and `mv` as long as nothing is overwritten.

**They ask about**

- `.env` files, keys and other files that look like secrets,
- deleting anything,
- everything outside the folder,
- the network, `sudo` and `git push`,
- changes in `.git` and in files that tell git or the agents what to do, such as `.git/hooks`,
  `.claude`, `opencode.json` or `AGENTS.md`,
- changes in files that other tools run by themselves, for example with a commit or when you open
  the folder in an editor: `.husky`, `.githooks`, `lefthook.yml`, `.pre-commit-config.yaml`,
  `.envrc`, `.vscode`, `.idea`, `.zed`, `.devcontainer`, `mise.toml` and the like,
- tests and builds, if a bot has changed what they run, such as `package.json` or a `Makefile`,
- every command that NobeBot cannot judge. That includes `python3`, `node` and shells, and
  every command with `>`, `$` or `&`. In a command with several parts, all of them have to be
  known.

**Always in this project** covers exactly the command that you see, for this team and in this
folder. It is not offered for programs that can do anything, such as `python3`, `node`, `sh` or
`sudo`, for deleting, for `git push`, or for commands with secrets or other folders. Bots ask again
if a file that says what the command does has changed. **Permanent permissions** in the settings
lists what you have allowed, and lets you revoke it.

Codex cannot ask while it works. What it does instead is [below](#codex).

Closing a window or a card never answers a question. It waits in the conversation until you
decide.

#### What bots may do in a folder

Choose this in the list of folders above the conversation, or in the settings:

| Permission | Meaning |
| --- | --- |
| **Normal** | As above. |
| **Read only** | The bots read, but change nothing and run no commands, whatever their role. |
| **No access** | No team starts there. |
| **Everything without asking** | Nobody asks in this folder. NobeBot shows a warning first. |

- **Read only** and **No access** also hold for the folders inside. A team that works in a
  folder around a blocked one gets the same block, because it could reach what is inside. The
  strictest one counts, and the list says which folder it comes from.
- **Everything without asking** is only for exactly this folder.
- A stricter permission stops the bots that work there at once. After a change from or to
  **Read only**, they begin with an empty memory, because the engines get other rules.
- Tasks on the board work in a copy of the folder, and have the permission of the folder.

#### Never ask

This switch in the settings is off at first, and turning it on shows a warning. Then no bot asks
about anything any more, in any folder. It can delete files, read secrets and send them away, and
run any command, also outside the project. The switch stays on after a restart, and only the
settings show whether it is on.

- The switches of a role still count. For bots that may not change files, NobeBot refuses
  commands that obviously do, but it cannot recognize all of them.
- Folders with **Read only** and **No access** stay as they are. Only these two can be changed in
  the meantime. NobeBot refuses commands that name such a folder. A program that runs somewhere
  else can still get there in a way that NobeBot does not see.

#### What NobeBot cannot do

These limits come from the engines. The settings list them as well.

- **All:** tests and builds run the code of the project, which the bots may have written. That code
  can use the network and other files without a question. Git can also show a secret that was
  committed once and deleted later.
- **OpenCode** does not ask about what you have allowed for good in OpenCode itself. Earlier
  versions of NobeBot saved permissions there, for whole programs such as `python3 *`. The panel
  shows them when you choose the folder and offers to revoke them. It also tells you when one was
  used.
- **Antigravity** does not ask before ordinary changes in the project, and maybe not before every
  file with secrets or every configuration of an agent. If NobeBot notices one, it says so in the
  conversation, but only afterwards. It also asks if it does not know in which folder a command
  would run.
- **Claude Code** cannot ask about files with secrets, so it does not open them at all, not even
  with **Never ask**.
- **Codex** cannot ask at all. A [sandbox](#codex) refuses what the others ask about, except for
  deleting files and running other commands in the project folder: that happens without a question.
- On Windows, only the simplest commands pass without a question, and only if they contain no
  quotes, pipes or backslashes.

### Antigravity

- Install the [Antigravity CLI](https://antigravity.google), also in
  [**Model providers**](#installing-the-providers), and sign in there or by running
  `agy` in a terminal. NobeBot starts this official program unchanged. It does not
  sign in for you, never reads your credentials, and only asks `agy login --status`.
- Every bot with Antigravity is a session of its own and uses the limits of your
  account.
- Your messages and code go to Google. With a personal account, Google may use
  them to improve its services, and its employees may read them. Turn off *Enable
  Telemetry* in the settings of Antigravity if you do not want that.
- NobeBot gives the bots rules of their own in
  `~/.gemini/antigravity-cli/nobebot-*/settings.json`. Your own settings stay as
  they are, and your own permission rules do not apply to the bots.

### Codex

- Install the [Codex CLI](https://learn.chatgpt.com/docs/codex/cli) 0.180.0 or a newer 0.x,
  also in [**Model providers**](#installing-the-providers), and sign in there or by running
  `codex login` in a terminal. The free plan of ChatGPT is enough.
  NobeBot starts this official program unchanged, with its documented command for scripts,
  `codex exec`. It does not sign in for you, never reads your credentials, and only asks
  `codex login status`.
- You see the models that Codex offers for your account. Without a choice, it is the one
  that you have set in Codex.
- The answers arrive message by message, not word by word. Codex does not tell more.
- When the limit of your account is used up, the work stops, and NobeBot says so with the
  words of Codex. It does not try again by itself, on the board neither.
- If `CODEX_API_KEY` or `OPENAI_API_KEY` is set where NobeBot starts, the bots do not get it.
- Your messages and code go to OpenAI. With a personal account, they may be used to improve
  the models, unless you turn that off in the settings of ChatGPT, under **Data controls**.
- The bots work without your settings of Codex, except for the model, and without those of the
  project: no rules, hooks, MCP servers or skills, except for the [skills](#skills) that you
  give them in NobeBot. They do get to know `AGENTS.md`.
- They have no access to the web.

Codex cannot ask you anything while it works. So NobeBot puts it into a sandbox for every
message, and what the sandbox does not allow is refused:

| In NobeBot | In Codex |
| --- | --- |
| Only reads, such as the boss and the reviewer | Reads the project and runs commands that cannot change anything. |
| Reads and runs commands, such as the tester | The same. Tests that write files into the project fail. |
| Reads, changes files and runs commands, such as the builder | Changes everything in the project folder and runs every command there, without a question. That includes deleting files. |
| Changes files, but runs no commands | Only reads, because Codex changes files with commands. |
| Files with secrets, and everything outside the folder | Closed. Only the system and the usual tools for building can be seen. |
| The network | Closed, so `npm install` and `git push` fail. |
| `.git`, `.claude`, `AGENTS.md`, `.husky`, `.vscode` and the like | Can be read, but not changed. |
| **Never ask**, or **Everything without asking** | Full access for bots that change files and run commands. All others stay as above. |
| **Read only** and **No access** for a folder | Hold in the sandbox, also with full access. |

If you take a permission away while a bot with Codex works, NobeBot stops it, because the
sandbox stays the same until the next message.

### Claude Code

This is an experiment, and off until you switch it on in **Model providers**. Before
that, NobeBot shows what it means:

- The bots use your account, and its
  [terms](https://code.claude.com/docs/en/legal-and-compliance) apply to you.
- Several bots use up the limits quickly.
- Anthropic may restrict your account, and has not confirmed that this use is
  allowed.

How it works:

- Install [Claude Code](https://claude.com/claude-code) 2.1.248 or newer, also in
  [**Model providers**](#installing-the-providers), and sign in there or by running `claude` in a
  terminal. NobeBot starts this official program unchanged. It does not sign in for you,
  never reads your credentials, and only asks `claude auth status`.
- If `ANTHROPIC_API_KEY` is set where NobeBot starts, Claude Code may use that key
  instead of your subscription, and you pay for it.
- Your messages and code go to Anthropic. The privacy settings of your Claude account
  say whether they may be used to improve the models.
- The bots work without your settings of Claude Code and without those of the project:
  no permission rules, hooks, plugins, MCP servers, skills or memory. They only have
  the [skills](#skills) that you give them in NobeBot. They do not get
  to know `CLAUDE.md` on their own either, so mention it if it matters.
- They cannot open any `.env` file or key, not even with your permission. This includes
  `.env.example`. They also cannot open files outside the project folder, except with
  commands that you allow.
- They have no access to the web, except with commands that you allow.
- Claude Code keeps the conversations with the others of this folder.

## Using the dock

The dock is a small bar with your bots, always on top of the other windows. It has the
bots of the chosen team, and those of the other teams that work or need you. The arrow at
the end lists all bots of the profile. Clicks next to the bar reach whatever is below.

The eyes and the ring of a bot say how it is doing:

| Ring | Bot | Meaning |
| --- | --- | --- |
| Blue, moving | looks around | It works. |
| Orange | hops | It waits for you, with a question or for a permission. |
| Green | smiles | It is done, and you have not looked at it yet. |
| Red | crossed eyes | Something went wrong. |
| None | eyes shut | It is free. |

- **Point at a bot** to see its card: the task, what it does now, and its last three steps
  with the time. **Click** the bot to keep the card open. Esc closes it.
- **Write in the card** to answer the bot or to give it a new task. It works in the tab and
  the folder that the card names. If the bot does not get the message, or cannot even begin
  with it, your text stays in the field and the card says why.
- **Permissions** are the same as in the panel. The card shows the whole command or file. If
  there is no room for all of it, you can only refuse it here, and a button opens the panel.
  What you want to allow for good can only be allowed in the panel. While the dock is on, a
  bot that needs a permission does not open the panel by itself.
- **Progress** like “3 of 5” is only there if the bot keeps a list of tasks and reports it.
  Otherwise the bar just moves, because nobody knows how much is left. OpenCode has such a
  list only as an experiment that is off by default, and the others do not report any.
- **Stop** ends the work. None of the engines can pause.
- When a bot is done or needs you, a bubble says so for five seconds. It does not show what
  was said.
- **Drag the bar** with the left mouse button. Every profile remembers its own place.
- A gray bot at the end stands for agents outside of the panel, for example OpenCode in a
  terminal with [our plugin](#connecting-opencode).
- Right-click the bar to open the panel or to quit.

You can turn the dock off in the settings. Closing the panel then quits NobeBot, because
there would be nothing left to click on. On Wayland, the desktop decides where the dock is,
so it cannot remember its place there.

## Updates

NobeBot looks for a new version of itself after its start and once a day. If there is one, a button
with an arrow appears in the bar on the left, above the one for the settings. It shows what has
changed. The same is in the settings, under **About**, with a button to check now.

- Nothing is downloaded before you click **Download and install**. You can cancel the download, and
  an interrupted one changes nothing.
- It never happens while a bot or a test of the [board](#the-board) works. If one begins during the
  download, the download ends, and you can try again later.
- NobeBot checks the signature of the file, puts it in the place of the old one, and starts again.
  Conversations, teams, boards and settings stay. As after every restart, there is
  nothing to undo any more.
- The AppImage replaces its own file, so the folder has to be yours. The file keeps its name, also if
  that has the old version in it.
- On Windows, the installer runs and shows how far it is. If Windows blocks it, NobeBot says so, and
  the old version still works.
- A copy from a `.deb` package belongs to the package manager, so NobeBot only leads you to the page
  with the new package. Install it like the first one. A copy that you have built yourself never looks
  on its own.
- The switch **Look for new versions** in **About** turns the checks off for all profiles. The button
  still works then.

What this sends is under [Privacy](#privacy).

## Quitting

Press Ctrl+Q in the panel, or right-click the dock and choose **Quit**. Closing the
panel only hides it while the dock is on, and quits NobeBot without the dock. If a bot
is still working, NobeBot asks first, unless you have turned that off in the settings.

## If something looks wrong

- If the transparent window looks broken or crashes, which can happen with some
  NVIDIA drivers on Linux, start NobeBot with `--solid-background`.
- On Wayland, the desktop decides whether a window may stay on top.

## Privacy

NobeBot is designed to work entirely on your machine: no telemetry, no
accounts, and no reading of API keys or `.env` files.

Coding agent plugins talk to the app over `127.0.0.1`, so nothing is reachable
from the network. A random token keeps websites and other users out. The events
contain no file paths, commands, prompts or file contents. See the
[event protocol](events.md).

The panel talks to OpenCode, Antigravity, Claude Code and Codex directly, as their
parent process, without using the network. They sign in to the model on their
own, send your messages to it, and store the conversation. To show and undo
changes, NobeBot keeps a copy of the project's files in memory while it runs, up
to a limit. It saves none of it, and never reads files that look like secrets
for this. For a [team from a description](#a-team-from-a-description), it sends the names
of the files and the configuration to the model that you choose, but only from a folder
that you choose as well. On your disk, it remembers the [tabs](#tabs) with their
conversations but without recognizable keys and passwords, the teams, the folders that you
trust, the commands that you always allow, your [skills](#skills), the [boards](#the-board) and the worktrees of
their cards, how the dock looks, and where it is. The last steps in the cards of the dock
are only kept while NobeBot runs.

NobeBot itself uses the internet when you install or update a provider, and when you add or
update a [skill](#skills) from GitHub. It then downloads the program from its publisher, or the
public repository from GitHub, and sends nothing about you or your projects.

The only connection that it makes on its own looks for [a new version](#updates), after the start and
once a day. It gets `latest.json` from the releases of NobeBot on GitHub, over an encrypted
connection. The request has no ID, and names neither your version nor your system, only the library
that sends it, `tauri-plugin-updater`. GitHub sees your IP address, and its
[privacy statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement)
says what happens with it. A switch in the settings, under **About**, turns this off.

The panel may read the clipboard. It does so only when you paste.
