import assert from "node:assert/strict";
import { test } from "node:test";

import { COLORS, SHAPES, type Look } from "../assets/shapes.ts";
import { newLook } from "../src/new-look.ts";
import { TeamDraft, worksWithoutTools } from "../src/panel/draft.ts";
import type { Player, Role, TeamProposal } from "../src/panel/view.ts";

const choice = { shapes: Object.keys(SHAPES) as Look["shape"][], colors: COLORS };
const haiku: Player = { engine: "claude", model: "haiku", effort: null };
const opus: Player = { engine: "claude", model: null, effort: "high" };

function bot(role: Role, name: string, player = haiku, instead_of: string | null = null) {
  return { role, name, why: `${name} is needed.`, ...player, instead_of };
}

function proposal(...bots: TeamProposal["bots"]): TeamProposal {
  return { name: "Shop", bots, twice: 0, dropped: 0, read: null };
}

function begin(...bots: TeamProposal["bots"]): TeamDraft {
  const draft = new TeamDraft((others) => newLook(others, choice));
  draft.take(proposal(bot("boss", "Ola"), ...bots));
  return draft;
}

const names = (draft: TeamDraft) => draft.bots.map(({ name }) => name);

test("the user can change everybody, but the boss stays the boss", () => {
  const draft = begin(bot("builder", "Cart"), bot("tester", "Check"));
  const [boss, builder, tester] = draft.bots.map(({ id }) => id) as [number, number, number];
  draft.change(builder, { name: "Payments", role: "designer", why: "Draws." });
  draft.change(tester, { role: "boss" });
  draft.change(boss, { role: "builder" });
  draft.change(boss, { name: "Ela" });
  assert.deepEqual(draft.bots.map(({ role }) => role), ["boss", "designer", "tester"]);
  draft.remove(tester);
  draft.remove(boss);
  assert.deepEqual(names(draft), ["Ela", "Payments"]);
  assert.equal(draft.bots[1]!.why, "Draws.");
});

test("everybody can play with one model, and gets their own back", () => {
  const draft = begin(bot("builder", "Cart", opus));
  draft.shared = haiku;
  assert.ok(draft.hires().every(({ model }) => model === "haiku"));
  assert.deepEqual(draft.wish("A shop", null, haiku).shared, haiku);
  draft.shared = null;
  assert.deepEqual(draft.hires().map(({ model, effort }) => [model, effort]), [["haiku", null], [null, "high"]]);
});

test("another model takes away the note about the missing one", () => {
  const draft = begin(bot("builder", "Cart", haiku, "gpt-99"));
  const { id, missed } = draft.bots[1]!;
  assert.equal(missed, "gpt-99");
  draft.play(id, opus);
  assert.equal(draft.bots[1]!.missed, null);
  assert.equal(draft.hires()[1]!.effort, "high");
});

test("a change starts from what the user has left", () => {
  const draft = begin(bot("builder", "Cart"), bot("designer", "Look"));
  draft.remove(draft.bots[2]!.id);
  draft.change(draft.bots[1]!.id, { name: "Payments" });
  const wish = draft.wish(" A shop ", "~/shop", haiku, " Add a tester ");
  assert.deepEqual([wish.goal, wish.folder, wish.change], ["A shop", "~/shop", "Add a tester"]);
  assert.deepEqual(wish.before.map(({ name }) => name), ["Ola", "Payments"]);
  // A new description has nothing to do with the team before.
  assert.deepEqual(draft.wish("Something else", null, haiku).before, []);
});

test("those who stay look the same, and nobody looks like somebody else", () => {
  const draft = begin(bot("builder", "Cart"), bot("custom", "Docs"));
  const [boss, builder, docs] = draft.bots.map(({ look }) => look);
  draft.name = "My shop";
  draft.take(proposal(bot("boss", "Ola"), bot("tester", "Check"), bot("custom", "Docs"), bot("builder", "Payments")));
  assert.equal(draft.name, "My shop");
  const looks = draft.bots.map(({ look }) => look);
  assert.deepEqual([looks[0], looks[2], looks[3]], [boss, docs, builder]);
  assert.equal(new Set(looks.map(({ color }) => color)).size, 4);
  assert.equal(new Set(draft.bots.map(({ id }) => id)).size, 4);
});

test("nobody can bring permissions", () => {
  const more = { may: { read: true, edit: true, run: true }, access: "unasked", allowed: ["rm"] };
  const draft = begin({ ...bot("custom", "Docs"), ...more });
  const expected = ["color", "effort", "engine", "model", "name", "role", "shape", "why"];
  for (const hire of draft.hires()) assert.deepEqual(Object.keys(hire).sort(), expected);
  const { before } = draft.wish("A shop", null, haiku, "More");
  assert.ok(before.every((bot) => !("may" in bot) && !("access" in bot)));
});

test("a custom role needs to know what it is for", () => {
  const draft = begin(bot("builder", "Cart"), bot("custom", "Docs"));
  draft.change(draft.bots[1]!.id, { why: "" });
  assert.equal(draft.incomplete(), undefined);
  draft.change(draft.bots[2]!.id, { why: "  " });
  assert.equal(draft.incomplete()?.name, "Docs");
});

test("an engine that needs tools cannot put a team together", () => {
  assert.deepEqual((["opencode", "claude", "antigravity", "codex"] as const).map(worksWithoutTools), [true, true, false, false]);
});
