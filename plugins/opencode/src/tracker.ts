import { createHash } from "node:crypto";
import { classify, type Task } from "./activity.ts";
import type { Location, SessionEvent, ToolCall, ToolResult } from "./opencode.ts";
import type { BotEvent, Outcome } from "./protocol.ts";

/** The OpenCode events the tracker needs. */
export const EVENT_TYPES: SessionEvent["type"][] = [
  "session.created",
  "session.inbox.enqueued",
  "session.step.started",
  "session.execution.started",
  "session.execution.succeeded",
  "session.execution.failed",
  "session.execution.interrupted",
  "session.archived",
  "session.deleted",
  "shell.exited",
];

interface Session {
  /** Subagents work for another session, so their end is not the end. */
  subagent: boolean;
  /** Whether the app knows this session. */
  reported: boolean;
}

/**
 * Translates what happens in OpenCode into events for the app.
 *
 * Only event types and hashed identifiers get through. Paths, commands and
 * everything else stay here.
 */
export class Tracker {
  readonly #location: Location;
  readonly #send: (event: BotEvent) => void;
  readonly #sessions = new Map<string, Session>();
  readonly #tasks = new Map<string, Task>();
  /** Test runs that moved to the background, by shell. */
  readonly #background = new Map<string, { session: string; call: string }>();

  constructor(location: Location, send: (event: BotEvent) => void) {
    this.#location = location;
    this.#send = send;
  }

  toolStarted(call: ToolCall): void {
    const task = classify(call.tool, call.input);
    this.#tasks.set(taskKey(call), task);
    this.#report(call.sessionID, {
      event: "tool.started",
      call: hash(call.id),
      activity: task.activity,
    });
  }

  toolFinished(call: ToolResult): void {
    const task = this.#tasks.get(taskKey(call)) ?? classify(call.tool, call.input);
    this.#tasks.delete(taskKey(call));

    let outcome: Outcome;
    if (call.status === "error") {
      outcome = isUsersChoice(call.error) ? "cancelled" : "failure";
    } else if (task.activity === "testing") {
      const output = Object(call.result.output) as { shellID?: unknown; exitCode?: unknown };
      if (typeof output.shellID === "string") {
        const { sessionID: session, id } = call;
        this.#background.set(output.shellID, { session, call: id });
        return;
      }
      outcome = task.conclusive ? exitOutcome(output.exitCode) : "cancelled";
    } else {
      // Many commands exit with 1 without anything being wrong, like `grep`.
      outcome = "success";
    }
    this.#report(call.sessionID, { event: "tool.finished", call: hash(call.id), outcome });
  }

  event(event: SessionEvent): void {
    if (event.type === "shell.exited") {
      const run = this.#background.get(event.data.id);
      if (!run) return;
      this.#background.delete(event.data.id);
      const outcome = event.data.status === "killed" ? "cancelled" : exitOutcome(event.data.exit);
      this.#report(run.session, { event: "tool.finished", call: hash(run.call), outcome });
      return;
    }

    const id = event.data.sessionID;
    if (this.#isHere(event.location)) this.#session(id);
    // OpenCode sends every event to the plugins of all open projects, and the
    // events about turns do not say which project they belong to.
    const session = this.#sessions.get(id);
    if (!session) return;

    switch (event.type) {
      case "session.created":
        session.subagent = event.data.parentID !== undefined;
        break;
      case "session.execution.started":
        this.#report(id, { event: "turn.started" });
        break;
      case "session.execution.succeeded":
        this.#endTurn(id, session, "success");
        break;
      case "session.execution.failed":
        this.#endTurn(id, session, "failure");
        break;
      case "session.execution.interrupted":
        this.#endTurn(id, session, "cancelled");
        break;
      case "session.archived":
      case "session.deleted":
        this.#close(id, session);
        this.#sessions.delete(id);
        break;
    }
  }

  /** Says goodbye to the app for all sessions. */
  close(): void {
    for (const [id, session] of this.#sessions) this.#close(id, session);
  }

  #endTurn(id: string, session: Session, outcome: Outcome): void {
    if (session.subagent) this.#close(id, session);
    else this.#report(id, { event: "turn.finished", outcome });
  }

  #close(id: string, session: Session): void {
    if (!session.reported) return;
    this.#send({ session: hash(id), event: "session.closed" });
    session.reported = false;
  }

  #report(id: string, event: DistributiveOmit<BotEvent, "session">): void {
    this.#session(id).reported = true;
    this.#send({ session: hash(id), ...event });
  }

  #session(id: string): Session {
    let session = this.#sessions.get(id);
    if (!session) {
      session = { subagent: false, reported: false };
      this.#sessions.set(id, session);
    }
    return session;
  }

  #isHere(location: Location | undefined): boolean {
    return (
      location !== undefined &&
      location.directory === this.#location.directory &&
      location.workspaceID === this.#location.workspaceID
    );
  }
}

type DistributiveOmit<T, K extends PropertyKey> = T extends unknown ? Omit<T, K> : never;

function taskKey(call: ToolCall): string {
  return `${call.sessionID} ${call.id}`;
}

function hash(id: string): string {
  return createHash("sha256").update(id).digest("hex").slice(0, 32);
}

function exitOutcome(exitCode: unknown): Outcome {
  if (typeof exitCode !== "number") return "cancelled";
  return exitCode === 0 ? "success" : "failure";
}

/** The user stopped the tool or did not allow it. The agent did not fail. */
function isUsersChoice(error: { error?: unknown; metadata?: { [key: string]: unknown } }): boolean {
  if (error.metadata?.interrupted === true) return true;
  const tag = (Object(error.error) as { _tag?: unknown })._tag;
  return typeof tag === "string" && tag.startsWith("Permission.");
}
