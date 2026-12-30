<img src="assets/logo.svg" alt="The logo of NobeBot" width="128">

# NobeBot

NobeBot is a desktop app in which a team of small pixel-art bots, run by the coding agents that
you already use, works on your projects while you watch, answer and decide.

**Website:** [nobe.run](https://nobe.run), with a demo that you can try in the browser.

<p align="center"><img src="docs/demo.gif" alt="A bot in NobeBot answers in the chat and changes two files. Then the team works on the cards of a board, and an accepted card moves to Done." width="800"></p>

> **Status:** version 0.1, early development. [Download it](#installing) for Linux, or as a beta for
> Windows. The version for macOS is on its way. NobeBot is source-available and free for
> [noncommercial use](#license).

NobeBot is an independent project. It is not affiliated with, endorsed by or reviewed by
OpenAI, Anthropic, Google or OpenCode. It runs their original programs on your computer.
Everyone uses their own account there, and is responsible for keeping to the terms of the
provider.

## Features

- **A team instead of one agent.** A boss plans and hands out tasks. Builders, testers, reviewers
  and designers do them, one at a time. Write roles of your own, or let a model propose a team.
- **An engine and a model for every bot.** Bots of one team can use different
  [engines](#engines).
- **A dock on your desktop** that shows what every bot does, and lets you answer, allow or stop
  without opening the app.
- **A task board.** Every card gets a git branch and a worktree of its own. You review the changes
  and accept them. NobeBot runs the tests before that, and never pushes.
- **Changes, undo and history.** See what the bots have changed, take back their last task, and
  look at the commits as a graph.
- **Permissions.** Usual work goes on without questions. Deleting files, secrets, the network and
  everything outside the project need your OK, as far as the engine
  [can ask](#limitations).
- **Skills** in the `SKILL.md` format, written by you or copied from a folder or from GitHub, for
  exactly the bots that you choose.
- **Tabs, several teams and profiles,** in English and Polish.
- **Signed updates,** which are only installed when you say so.

The [guide](docs/guide.md) describes all of it in detail.

## Requirements

- **Linux** on x64 with WebKitGTK 4.1. The packages are made on Ubuntu 24.04, so they may not start
  on older systems.
- **Windows** 10 or 11 on x64, as a beta: the tests pass there, but the app was hardly used yet.
- **macOS** is in preparation. There is code for it, but no version to download.
- **Git** 2.38 or newer, for the board, the history and the changes of a repository.
- At least one of the [engines](#engines). NobeBot can install them for you.
- Only for building it yourself: [Node.js](https://nodejs.org) (LTS), the current stable
  [Rust](https://rustup.rs), and the
  [system dependencies of Tauri](https://v2.tauri.app/start/prerequisites/).

## Installing

Get the file for your system from the
[latest release](https://github.com/noberun/nobebot/releases/latest):

| System | File | Updates |
| --- | --- | --- |
| Linux | `.AppImage`: make it executable, and start it | [In the app](#updates) |
| Debian and Ubuntu | `.deb`: `sudo apt install ./nobebot_*_amd64.deb` | The app shows a link |
| Windows (beta) | `-setup.exe` | [In the app](#updates) |
| macOS | In preparation | |

### Checking the download

`SHA256SUMS` in the release has the checksum of every file. Compare it before you start an
installer. On Linux, in the folder with your downloads:

```sh
sha256sum --check --ignore-missing SHA256SUMS
```

On Windows, in PowerShell, compare the result with the line in `SHA256SUMS`. Capital letters do not
matter:

```powershell
Get-FileHash .\NobeBot_0.1.0_x64-setup.exe -Algorithm SHA256
```

If they differ, do not open the file, and download it again. The same checksum means that you have
the file from this release. It does not say anything else about the file.

### Warnings on Windows

The installer for Windows has no certificate for signing code yet, so Windows does not know who has
made it.

- **SmartScreen** may say that it has protected your PC, with an unknown publisher. That is expected
  here, but it is also what you would see with a fake. So only go on if the file comes from the page
  above and its checksum is right. **More info** then shows the button to run this one file.
- **Smart App Control** in Windows 11 may block the installer or the app completely, and has no
  exception for a single app. Then NobeBot does not work on this computer yet. Leave Smart App
  Control on, and use NobeBot on another computer or wait for a version with a certificate.

Do not switch off any protection of Windows for NobeBot.

### Updates

NobeBot looks for a new version after its start and once a day, and shows you what has changed. It
downloads and installs one only when you click, and never while a bot works. Then it starts again,
with your conversations, teams and settings. It only accepts files that were signed with the key of
NobeBot. **About** in the settings has a button to check now, and a switch that turns the checks off.
See [what they send](#privacy).

## Building it yourself

```sh
git clone https://github.com/noberun/nobebot.git
cd nobebot
npm ci
npm run tauri dev
```

The first start shows which engines are installed, and has buttons to install them and to sign in.
Then choose a folder, agree that the bots may
work there, and write what you want to build. Commit your own work first.

```sh
# Build a .deb package and an AppImage. They end up in src-tauri/target/release/bundle.
npm run tauri build -- --bundles deb,appimage

# See the bots without any engine.
npm run tauri dev -- -- -- --demo
```

If the window looks broken, which can happen with some NVIDIA drivers, start NobeBot with
`--solid-background`.

## Engines

NobeBot starts the official, unmodified programs. You sign in to them yourself, in your terminal.

| Engine | Works with | Tested with | Your messages and code go to |
| --- | --- | --- | --- |
| [OpenCode](https://opencode.ai) | 2.x | 2.6.7 | The provider of the model that you choose. Some models are free and need no account. |
| [Antigravity CLI](https://antigravity.google) | 1.x | 1.6.3 | Google |
| [Codex CLI](https://learn.chatgpt.com/docs/codex/cli) | 0.x from 0.180.0 | 0.180.0 | OpenAI |
| [Claude Code](https://claude.com/claude-code), an experiment | 2.x from 2.1.248 | 2.1.357 | Anthropic |

- **Claude Code** is off until you agree to a warning: Anthropic has not confirmed that this use of
  a subscription is allowed, and may restrict your account.
- **Codex** cannot ask you anything while it works, so a sandbox decides instead.
- A team uses up more of your limits than a single agent, because every bot has a conversation of
  its own.
- An [OpenCode plugin](plugins/opencode/README.md) also shows sessions from your terminal in the
  dock.

## Privacy

- No telemetry, no account and no server of ours. The statistics stay on your computer.
- NobeBot never reads or stores the credentials of the engines.
- Your messages, and whatever the bots read, go to the model of the engine. The terms and settings
  of its provider say what happens there.
- NobeBot itself uses the internet for only two things:
  - When you ask it to install or update an engine, or to get a skill from GitHub.
  - To look for [a new version](#updates), after its start and once a day. It gets one file,
    `latest.json`, from the releases of this repository on GitHub. The request has no ID, and says
    neither your version nor anything about you or your projects. As with every connection, GitHub
    sees your IP address. You can turn this off in the settings, under **About**.
- Conversations, teams and settings are files that only your user can read. Recognizable keys and
  passwords are masked in the conversations. The engines keep records of their own.

[More about privacy](docs/guide.md#privacy), and [what the plugin sends](docs/events.md).

## Limitations

- **NobeBot is no sandbox.** Bots change files and run the tests and builds of your project
  without a question, and that code can do whatever you can do on your computer. Use folders that
  you trust, and git.
- Not every engine can ask about everything. Codex deletes files in the project without a
  question, and Antigravity may read a secret before NobeBot can tell you. The guide has
  [the whole list](docs/guide.md#what-nobebot-cannot-do).
- **Never ask** in the settings switches off all questions, also for deleting, for secrets and for
  the network.
- Models make mistakes. Read the changes before you accept them.
- NobeBot recognizes secrets by their names and by how they usually look, so it can miss one.
- On Wayland, the desktop decides where the dock is and whether it stays on top.
- Going on with a conversation of Antigravity after a restart was not tested yet.

## Contributing and security

See [CONTRIBUTING.md](CONTRIBUTING.md), also for the checks to run. Report security problems
privately, as [SECURITY.md](SECURITY.md) says. The [roadmap](docs/roadmap.md) also explains how
things work inside.

## License

NobeBot is source-available: you can read the code, change it and share it, for any
noncommercial purpose.

- **Source code:** [PolyForm Noncommercial License 1.0.0](LICENSE).
- **Commercial use**, such as paid work for a client: needs a commercial license, which is
  not for sale yet. See [COMMERCIAL.md](COMMERCIAL.md).
- **Artwork in `assets/`:** not covered by that license. All rights reserved, see
  [assets/LICENSE.md](assets/LICENSE.md). If you distribute a modified version,
  replace it with your own artwork. You may use and modify it locally and in
  forks only to prepare a contribution to this project.
- **Libraries** that are built in: their licenses are in
  [third-party.txt](src-tauri/licenses/third-party.txt), and in the folder `licenses` of
  every installed copy.
- **Logos** of models and providers: trademarks of their owners, see
  [docs/third-party.md](docs/third-party.md).

Required Notice: Copyright (c) 2026 NobeBot (https://github.com/noberun/nobebot)
