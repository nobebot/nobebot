import type { Activity } from "./protocol.ts";
import { testRun } from "./test-command.ts";

const ACTIVITIES: Record<string, Activity> = {
  read: "reading",
  glob: "reading",
  grep: "reading",
  webfetch: "reading",
  websearch: "reading",
  edit: "writing",
  write: "writing",
  patch: "writing",
};

export interface Task {
  activity: Activity;
  /** Whether the exit code of a test run says how the tests went. */
  conclusive: boolean;
}

/** Decides what a tool call looks like from the outside. */
export function classify(tool: string, input: unknown): Task {
  if (tool === "shell") {
    const run = testRun(shellCommand(input));
    return { activity: run ? "testing" : "other", conclusive: run === "conclusive" };
  }
  const activity = Object.hasOwn(ACTIVITIES, tool) ? ACTIVITIES[tool]! : "other";
  return { activity, conclusive: false };
}

function shellCommand(input: unknown): string {
  if (typeof input === "object" && input !== null && "command" in input) {
    if (typeof input.command === "string") return input.command;
  }
  return "";
}
