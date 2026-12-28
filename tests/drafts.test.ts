import assert from "node:assert/strict";
import { test } from "node:test";

import { Drafts } from "../src/dock/drafts.ts";
import type { Entry, What } from "../src/dock/view.ts";

const BOT = 2;
const at = (time: number, ...whats: What[]) => [
  { id: BOT, entries: whats.map((what, index): Entry => ({ at: time + index, what, target: "" })) },
];

function sent(): Drafts {
  const drafts = new Drafts();
  drafts.write(BOT, "Build a game");
  drafts.send(BOT, "Build a game", 1000);
  assert.equal(drafts.read(BOT), "");
  return drafts;
}

test("a message that nobody has got comes back", () => {
  const drafts = sent();
  drafts.keep(BOT);
  assert.equal(drafts.read(BOT), "Build a game");
});

test("what the user has written since then is more important", () => {
  const drafts = sent();
  drafts.write(BOT, "Something else");
  drafts.keep(BOT);
  assert.equal(drafts.read(BOT), "Something else");
});

test("a message comes back if the bot could not begin", () => {
  const drafts = sent();
  drafts.follow(at(500, "failed"));
  assert.equal(drafts.read(BOT), "", "this was about an older one");
  drafts.follow(at(1000, "task"));
  drafts.follow(at(1000, "task", "failed"));
  assert.equal(drafts.read(BOT), "Build a game");
});

test("a message stays away once the bot has done something", () => {
  for (const what of ["read", "done", "question", "stopped"] as const) {
    const drafts = sent();
    drafts.follow(at(1000, "task", what));
    drafts.follow(at(2000, "task", "failed"));
    assert.equal(drafts.read(BOT), "", what);
  }
});

test("the failure of a later task brings nothing back", () => {
  const drafts = sent();
  drafts.follow(at(1000, "task"));
  drafts.follow(at(3000, "task"));
  drafts.follow(at(3000, "task", "failed"));
  assert.equal(drafts.read(BOT), "");
});
