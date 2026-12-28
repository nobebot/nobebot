# Event protocol

How a coding agent plugin tells NobeBot what its agent is doing. Any tool on the
same machine can use it.

## Finding the app

While NobeBot runs, it keeps a file named `endpoint.json` in its data folder:

| System  | Folder                                                         |
| ------- | -------------------------------------------------------------- |
| Linux   | `${XDG_DATA_HOME:-~/.local/share}/io.github.nobebot.nobebot`   |
| macOS   | `~/Library/Application Support/io.github.nobebot.nobebot`      |
| Windows | `%LOCALAPPDATA%\io.github.nobebot.nobebot`                     |

```json
{ "protocol": 1, "port": 40123, "token": "64 hex characters" }
```

The port and the token change on every start, so read the file again when a
request fails. If the file is missing, NobeBot is not running. After a crash an
old file may stay behind. A plugin must treat every failure as "NobeBot is not
there" and must never slow down or break the agent because of it.

If `protocol` is not `1`, do not send anything.

## Sending an event

```http
POST /v1/events HTTP/1.1
Host: 127.0.0.1:40123
Authorization: Bearer <token>

{"source":"opencode","session":"a1b2","event":"tool.started","call":"c1","activity":"reading"}
```

One request carries one event, up to 16 KiB. Send events of one session in
order: wait for the response before sending the next one.

| Status | Meaning                                                     |
| ------ | ----------------------------------------------------------- |
| 204    | Accepted.                                                   |
| 400    | Not a valid event. The body says why.                       |
| 401    | Missing or wrong token.                                     |
| 403    | Wrong `Host`, or an `Origin` header, which browsers send.   |
| 413    | Too large.                                                  |

## Events

Every event has these fields:

- `source`: the tool, for example `opencode`.
- `session`: tells apart the sessions of one source.
- `event`: one of the types below.

| `event`          | More fields                 | Send it when                            |
| ---------------- | --------------------------- | --------------------------------------- |
| `turn.started`   |                             | the agent starts working on a prompt    |
| `tool.started`   | `call`, `activity`          | a tool starts                           |
| `tool.finished`  | `call`, `outcome`           | that tool ends                          |
| `turn.finished`  | `outcome`                   | the agent is done with the prompt       |
| `session.closed` |                             | no more events will come                |

- `call` connects the start and the end of one tool. Tools may overlap.
- `activity` is `reading`, `writing`, `testing` or `other`.
- `outcome` is `success`, `failure` or `cancelled`. A test command that exits
  with a non-zero code is a `failure`. Use `cancelled` when the user stopped it,
  or when you cannot tell how it went.

Identifiers have 1 to 128 printable ASCII characters without spaces. Unknown
fields are ignored.

**Do not send file paths, commands, prompts, file contents or anything else
about the user's work.** Classify tools inside the plugin, and use random or
hashed identifiers.

## What the bot shows

Each session has its own state. The gray bot at the end of the dock stands for all
sessions outside of the panel, and shows the most noteworthy one: error, success, testing, writing, reading, idle, sleeping, in this order.

- Activities stay visible for 3 seconds after their tool has finished.
- Tests are shown for at least 2 seconds before their result.
- Success and error are shown for 4 seconds.
- A bot falls asleep after 2 minutes without events, unless a tool is running.
- A tool that has not finished after 30 minutes no longer counts.
