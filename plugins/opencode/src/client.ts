import { readFile } from "node:fs/promises";
import { request } from "node:http";
import { homedir } from "node:os";
import { isAbsolute, join } from "node:path";
import type { BotEvent } from "./protocol.ts";

const PROTOCOL = 1;
const TIMEOUT_MS = 1000;
/** How long to leave the app alone after it did not answer. */
const PAUSE_MS = 5000;
const MAX_WAITING = 200;

interface Endpoint {
  port: number;
  token: string;
}

/**
 * Sends events to the app, one at a time and in order.
 *
 * Nothing here ever throws or makes the caller wait: when the app is not
 * running, events are simply dropped.
 */
export class BotClient {
  readonly #file: string;
  #endpoint: Endpoint | undefined;
  #queue: Promise<void> = Promise.resolve();
  #waiting = 0;
  #pausedUntil = 0;

  constructor(file = endpointFile()) {
    this.#file = file;
  }

  send(event: BotEvent): void {
    if (this.#waiting >= MAX_WAITING) return;
    this.#waiting++;
    this.#queue = this.#queue
      .then(() => this.#deliver(JSON.stringify({ source: "opencode", ...event })))
      .catch(() => {})
      .finally(() => this.#waiting--);
  }

  /** Waits until everything is sent, but not for long. */
  async flush(): Promise<void> {
    let timer: NodeJS.Timeout | undefined;
    const timeout = new Promise<void>((resolve) => {
      timer = setTimeout(resolve, TIMEOUT_MS);
    });
    await Promise.race([this.#queue, timeout]);
    clearTimeout(timer);
  }

  async #deliver(body: string): Promise<void> {
    if (Date.now() < this.#pausedUntil) return;
    if (this.#endpoint && (await post(this.#endpoint, body))) return;

    // The app may have been started again, with a new port and token.
    const previous = this.#endpoint;
    this.#endpoint = await readEndpoint(this.#file);
    if (!this.#endpoint) return;
    const isNew = this.#endpoint.token !== previous?.token;
    if (!isNew || !(await post(this.#endpoint, body))) {
      this.#pausedUntil = Date.now() + PAUSE_MS;
    }
  }
}

/** Returns whether the app got the event. */
function post(endpoint: Endpoint, body: string): Promise<boolean> {
  return new Promise((resolve) => {
    // Not `fetch`: OpenCode's runtime would send it, with the token, through
    // the proxy from HTTP_PROXY.
    const outgoing = request(
      {
        host: "127.0.0.1",
        port: endpoint.port,
        method: "POST",
        path: "/v1/events",
        agent: false,
        headers: {
          authorization: `Bearer ${endpoint.token}`,
          "content-type": "application/json",
          "content-length": Buffer.byteLength(body),
        },
        signal: AbortSignal.timeout(TIMEOUT_MS),
      },
      (response) => {
        response.resume();
        // Sending an event again does not help when the app rejects it.
        resolve(response.statusCode === 204 || response.statusCode === 400);
      },
    );
    outgoing.on("error", () => resolve(false));
    outgoing.end(body);
  });
}

async function readEndpoint(file: string): Promise<Endpoint | undefined> {
  try {
    const { protocol, port, token } = JSON.parse(await readFile(file, "utf8"));
    const valid =
      protocol === PROTOCOL &&
      Number.isInteger(port) &&
      typeof token === "string" &&
      /^[0-9a-f]{64}$/.test(token);
    return valid ? { port, token } : undefined;
  } catch {
    return undefined;
  }
}

/** The app's local data folder, as Tauri chooses it. */
export function endpointFile(
  platform: NodeJS.Platform = process.platform,
  env: NodeJS.ProcessEnv = process.env,
  home = homedir(),
): string {
  let data: string;
  if (platform === "win32") {
    data = env.LOCALAPPDATA ?? join(home, "AppData", "Local");
  } else if (platform === "darwin") {
    data = join(home, "Library", "Application Support");
  } else {
    const xdg = env.XDG_DATA_HOME;
    data = xdg && isAbsolute(xdg) ? xdg : join(home, ".local", "share");
  }
  return join(data, "io.github.nobebot.nobebot", "endpoint.json");
}
