import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { BotClient, endpointFile } from "../src/client.ts";

let dir: string;
let file: string;
const servers: Server[] = [];

before(async () => {
  dir = await mkdtemp(join(tmpdir(), "nobebot-client-"));
  file = join(dir, "endpoint.json");
});

after(async () => {
  for (const server of servers) server.close();
  await rm(dir, { recursive: true });
});

/** A stand-in for the app that records the sessions it hears from. */
async function startApp(token: string) {
  const heard: string[] = [];
  const server = createServer(async (request, response) => {
    let body = "";
    for await (const chunk of request) body += chunk;
    const allowed = request.headers.authorization === `Bearer ${token}`;
    if (allowed) heard.push(JSON.parse(body).session);
    response.writeHead(allowed ? 204 : 401).end();
  });
  servers.push(server);
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address() as AddressInfo;
  await writeFile(file, JSON.stringify({ protocol: 1, port, token }));
  return heard;
}

const event = (session: string) => ({ session, event: "turn.started" }) as const;

test("does nothing when the app is not running", async () => {
  const client = new BotClient(join(dir, "missing.json"));
  client.send(event("a"));
  await client.flush();
});

test("keeps the order and finds the app again after a restart", async () => {
  // Nothing may go through a proxy, least of all the token.
  process.env.HTTP_PROXY = process.env.http_proxy = "http://127.0.0.1:9";
  const client = new BotClient(file);

  const first = await startApp("a".repeat(64));
  for (const session of ["1", "2", "3"]) client.send(event(session));
  await client.flush();
  assert.deepEqual(first, ["1", "2", "3"]);

  const second = await startApp("b".repeat(64));
  servers[0]!.close();
  client.send(event("4"));
  await client.flush();
  assert.deepEqual(first, ["1", "2", "3"]);
  assert.deepEqual(second, ["4"]);
});

test("ignores an endpoint it does not understand", async () => {
  const heard = await startApp("c".repeat(64));
  await writeFile(file, JSON.stringify({ protocol: 2, port: 1, token: "c".repeat(64) }));
  const client = new BotClient(file);
  client.send(event("a"));
  await client.flush();
  assert.deepEqual(heard, []);
});

test("looks where the app keeps its data", { skip: process.platform === "win32" }, () => {
  const tail = "io.github.nobebot.nobebot/endpoint.json";
  const find = (platform: NodeJS.Platform, env = {}) => endpointFile(platform, env, "/home/me");
  assert.equal(find("linux"), `/home/me/.local/share/${tail}`);
  assert.equal(find("linux", { XDG_DATA_HOME: "/data" }), `/data/${tail}`);
  assert.equal(find("linux", { XDG_DATA_HOME: "relative" }), `/home/me/.local/share/${tail}`);
  assert.equal(find("darwin"), `/home/me/Library/Application Support/${tail}`);
  assert.equal(find("win32", { LOCALAPPDATA: "/local" }), `/local/${tail}`);
});
