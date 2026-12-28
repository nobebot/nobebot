import { BotClient } from "./client.ts";
import type { Plugin } from "./opencode.ts";
import { EVENT_TYPES, Tracker } from "./tracker.ts";

const plugin: Plugin = {
  id: "nobebot",
  async setup(ctx) {
    const client = new BotClient();
    const tracker = new Tracker(ctx.location, (event) => client.send(event));
    const stop = new AbortController();

    await ctx.tool.hook("execute.before", (call) => quietly(() => tracker.toolStarted(call)));
    await ctx.tool.hook("execute.after", (call) => quietly(() => tracker.toolFinished(call)));

    const events = ctx.event.subscribe({ types: EVENT_TYPES, signal: stop.signal });
    void (async () => {
      for await (const event of events) quietly(() => tracker.event(event));
    })().catch(() => {});

    return async () => {
      stop.abort();
      tracker.close();
      await client.flush();
    };
  },
};

export default plugin;

/** A bug in a desktop toy must never get in the way of the agent. */
function quietly(action: () => void): void {
  try {
    action();
  } catch {
    // Nothing useful to do.
  }
}
