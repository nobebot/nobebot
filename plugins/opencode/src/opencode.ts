/**
 * The part of OpenCode's plugin API that we use, as of OpenCode 2.6.7.
 *
 * The official types are in `@opencode/plugin`. They are not a dependency,
 * because that package brings in hundreds of others.
 */
export interface Plugin {
  readonly id: string;
  readonly setup: (context: Context) => Promise<() => Promise<void>>;
}

export interface Context {
  readonly location: Location;
  readonly event: {
    readonly subscribe: (options: {
      types: SessionEvent["type"][];
      signal: AbortSignal;
    }) => AsyncIterable<SessionEvent>;
  };
  readonly tool: {
    readonly hook: {
      (name: "execute.before", callback: (call: ToolCall) => void): Promise<unknown>;
      (name: "execute.after", callback: (call: ToolResult) => void): Promise<unknown>;
    };
  };
}

export interface Location {
  readonly directory: string;
  readonly workspaceID?: string;
}

export interface ToolCall {
  readonly tool: string;
  readonly sessionID: string;
  readonly id: string;
  readonly input: unknown;
}

export type ToolResult = ToolCall &
  (
    | { readonly status: "completed"; readonly result: { readonly output?: unknown } }
    | {
        readonly status: "error";
        readonly error: {
          readonly error?: unknown;
          readonly metadata?: { readonly [key: string]: unknown };
        };
      }
  );

export type SessionEvent = { readonly location?: Location } & (
  | {
      readonly type: "session.created";
      readonly data: { readonly sessionID: string; readonly parentID?: string };
    }
  | {
      readonly type:
        | "session.inbox.enqueued"
        | "session.step.started"
        | "session.execution.started"
        | "session.execution.succeeded"
        | "session.execution.failed"
        | "session.execution.interrupted"
        | "session.archived"
        | "session.deleted";
      readonly data: { readonly sessionID: string };
    }
  | {
      readonly type: "shell.exited";
      readonly data: {
        readonly id: string;
        readonly exit?: number;
        readonly status: "running" | "exited" | "timeout" | "killed";
      };
    }
);
