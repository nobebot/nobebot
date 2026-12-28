import assert from "node:assert/strict";
import { test } from "node:test";
import type { SessionEvent } from "../src/opencode.ts";
import type { BotEvent } from "../src/protocol.ts";
import { Tracker } from "../src/tracker.ts";

const HERE = { directory: "/secret/project" };

/** A tracker that records what it sends in short notation. */
function setup() {
  const sent: BotEvent[] = [];
  const tracker = new Tracker(HERE, (event) => sent.push(event));
  const event = (type: SessionEvent["type"], data: object, location?: object) =>
    tracker.event({ type, data, location } as unknown as SessionEvent);
  const open = (sessionID: string, data = {}) =>
    event("session.created", { sessionID, ...data }, HERE);
  const run = (tool: string, input: object, end: object, sessionID = "s") => {
    const call = { tool, input, sessionID, id: "c" };
    tracker.toolStarted(call);
    tracker.toolFinished({ ...call, ...end } as never);
  };
  const summary = () =>
    sent.splice(0).map((e) => {
      const detail = "activity" in e ? e.activity : "outcome" in e ? e.outcome : "";
      return `${e.event} ${detail}`.trim();
    });
  return { tracker, sent, event, open, run, summary };
}

const completed = (output: object = {}) => ({ status: "completed", result: { output } });

test("reports a whole turn", () => {
  const { event, open, run, summary } = setup();
  open("s");
  event("session.execution.started", { sessionID: "s" });
  run("read", { path: "/secret/a" }, completed());
  run("edit", { path: "/secret/a" }, completed());
  run("todo", {}, completed());
  event("session.execution.succeeded", { sessionID: "s" });
  assert.deepEqual(summary(), [
    "turn.started",
    "tool.started reading",
    "tool.finished success",
    "tool.started writing",
    "tool.finished success",
    "tool.started other",
    "tool.finished success",
    "turn.finished success",
  ]);
});

test("the exit code matters only for tests", () => {
  const { run, summary } = setup();
  const finish = (command: string, exitCode: number | null) => {
    run("shell", { command }, completed({ exitCode }));
    return summary();
  };
  assert.deepEqual(finish("npm test", 0), ["tool.started testing", "tool.finished success"]);
  assert.deepEqual(finish("npm test", 1), ["tool.started testing", "tool.finished failure"]);
  assert.deepEqual(finish("npm test", null), ["tool.started testing", "tool.finished cancelled"]);
  assert.deepEqual(finish("npm test | tail", 0), [
    "tool.started testing",
    "tool.finished cancelled",
  ]);
  assert.deepEqual(finish("grep x y", 1), ["tool.started other", "tool.finished success"]);
});

test("a failed tool is a failure, a refused or stopped one is not", () => {
  const { run, summary } = setup();
  run("edit", {}, { status: "error", error: {} });
  run("edit", {}, { status: "error", error: { error: { _tag: "Permission.BlockedError" } } });
  run("edit", {}, { status: "error", error: { metadata: { interrupted: true } } });
  assert.deepEqual(summary(), [
    "tool.started writing",
    "tool.finished failure",
    "tool.started writing",
    "tool.finished cancelled",
    "tool.started writing",
    "tool.finished cancelled",
  ]);
});

test("waits for tests in the background", () => {
  const { event, run, summary } = setup();
  run("shell", { command: "npm test" }, completed({ exitCode: null, shellID: "sh1" }));
  event("shell.exited", { id: "other", exit: 0, status: "exited" });
  assert.deepEqual(summary(), ["tool.started testing"]);
  event("shell.exited", { id: "sh1", exit: 1, status: "exited" });
  assert.deepEqual(summary(), ["tool.finished failure"]);
});

test("ignores sessions of other projects", () => {
  const { event, summary } = setup();
  event("session.created", { sessionID: "x" }, { directory: "/other" });
  event("session.execution.started", { sessionID: "x" });
  event("session.execution.succeeded", { sessionID: "x" });
  assert.deepEqual(summary(), []);
});

test("a finished subagent is no reason to celebrate", () => {
  const { event, open, summary } = setup();
  open("child", { parentID: "s" });
  event("session.execution.started", { sessionID: "child" });
  event("session.execution.succeeded", { sessionID: "child" });
  assert.deepEqual(summary(), ["turn.started", "session.closed"]);
});

test("closes every reported session once", () => {
  const { tracker, event, open, summary } = setup();
  open("quiet");
  open("s");
  event("session.execution.started", { sessionID: "s" });
  tracker.close();
  tracker.close();
  assert.deepEqual(summary(), ["turn.started", "session.closed"]);
});

test("nothing about the work leaves the plugin", () => {
  const { sent, open, event, run } = setup();
  open("ses_secret", { title: "secret" });
  event("session.execution.started", { sessionID: "ses_secret" });
  run("shell", { command: "npm test secret" }, completed({ exitCode: 0, output: "secret" }), "ses_secret");
  run("read", { path: "/secret" }, { status: "error", error: { message: "secret" } }, "ses_secret");
  event("session.execution.failed", { sessionID: "ses_secret", error: { message: "secret" } });
  assert.equal(sent.length, 6);
  assert.doesNotMatch(JSON.stringify(sent), /secret/);
});
