/** Events understood by the app. See docs/events.md. */
export type BotEvent = { session: string } & (
  | { event: "turn.started" }
  | { event: "tool.started"; call: string; activity: Activity }
  | { event: "tool.finished"; call: string; outcome: Outcome }
  | { event: "turn.finished"; outcome: Outcome }
  | { event: "session.closed" }
);

export type Activity = "reading" | "writing" | "testing" | "other";
export type Outcome = "success" | "failure" | "cancelled";
