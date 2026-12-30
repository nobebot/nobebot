# NobeBot plugin for OpenCode

Shows what OpenCode is doing on your NobeBot. It needs OpenCode 2 and was tested
with version 2.6.7. OpenCode 1 is not supported.

## Install

The plugin is not published yet. Copy this folder into OpenCode's plugin folder.
There is nothing to build.

On Linux and macOS, from the root of the repository:

```sh
mkdir -p ~/.config/opencode/plugins
rm -rf ~/.config/opencode/plugins/nobebot
cp -r plugins/opencode ~/.config/opencode/plugins/nobebot
```

On Windows, copy it to `%USERPROFILE%\.config\opencode\plugins\nobebot`.

To use the plugin in one project only, copy it to `.opencode/plugins/nobebot` in
that project instead. Do not do both. Repeat the copy to update the plugin.

Start NobeBot and OpenCode in any order. `/plugins` in OpenCode should list
`nobebot` once.

### If it does not work

- **"Plugin failed to load":** OpenCode was probably pointed at a folder that
  went away, for example because Git switched to another branch. That is why the
  plugin should be a copy, and not a path into a repository you work in.
- **The bot does not react:** run `opencode reload`. If that does not help, run
  `opencode service restart`, which also stops running agents.

## What the bot shows

| OpenCode                                             | Bot              |
| ---------------------------------------------------- | ---------------- |
| `read`, `glob`, `grep`, `webfetch`, `websearch`      | reading          |
| `edit`, `write`, `patch`                             | writing          |
| `shell` with a command that runs tests               | testing          |
| tests pass, or the agent finishes                    | success          |
| tests fail, a tool fails, or the agent stops with an error | error      |

- Other commands that exit with a non-zero code are not errors. `grep` does that
  whenever it finds nothing.
- In a command like `npm test | tail`, the exit code does not say how the tests
  went. The bot shows the tests, but no result.
- Test commands are recognized by name, for common tools such as npm, Vitest,
  pytest, Cargo, Go, Gradle and Make.
- Stopping the agent, or refusing a permission, is not an error.

## Privacy

The plugin looks at tool names, shell commands and exit codes inside OpenCode,
and sends only event types and hashed identifiers to NobeBot on `127.0.0.1`. See
the [event protocol](../../docs/events.md).

## Development

From the root of the repository:

```sh
npm install
npm run check:plugin
npm run test:plugin
```

## License

The plugin is a part of NobeBot and source-available under the
[PolyForm Noncommercial License 1.0.0](https://polyformproject.org/licenses/noncommercial/1.0.0).
Commercial use needs a [commercial license](https://github.com/noberun/nobebot/blob/main/COMMERCIAL.md).

Required Notice: Copyright (c) 2026 NobeBot (https://github.com/noberun/nobebot)
