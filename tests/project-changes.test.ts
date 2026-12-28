import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import { isUnchanged, RECENT, sortCards } from "../src/panel/project-changes.ts";
import type { Card, Column, FolderChanges } from "../src/panel/view.ts";

const card = (id: number, column: Column, team = 1) => ({ id, column, team }) as Card;
const ids = (cards: Card[]) => cards.map(({ id }) => id);
const folder = (source: FolderChanges["source"], files = 0): FolderChanges => ({
  source,
  files: [],
  size: { files, added: 0, removed: 0 },
  partial: false,
});

test("shows what is open, and then what was accepted last", () => {
  const cards = [card(1, "done"), card(2, "review"), card(3, "queue"), card(4, "progress"), card(5, "done")];
  const { open, done, older, others } = sortCards(cards, null, null);
  assert.deepEqual([ids(open), ids(done), older, others], [[4, 2], [5, 1], 0, 0]);
});

test("an old card is there if the user has come for it", () => {
  const cards = Array.from({ length: RECENT + 3 }, (_, index) => card(index + 1, "done"));
  const usual = sortCards(cards, null, null);
  assert.equal(usual.done.length, RECENT);
  assert.equal(usual.older, 3);
  assert.ok(!ids(usual.done).includes(1));
  const wanted = sortCards(cards, null, 1);
  assert.deepEqual([ids(wanted.done).at(-1), wanted.older], [1, 2]);
});

test("says how many cards of other teams there are", () => {
  const cards = [card(1, "done", 2), card(2, "review"), card(3, "progress", 2), card(4, "queue", 2)];
  const { open, done, others } = sortCards(cards, 1, null);
  assert.deepEqual([ids(open), ids(done), others], [[2], [], 2]);
  assert.deepEqual(ids(sortCards(cards, 1, 3).open), [3, 2]);
});

test("only says that nothing has changed if that is true", () => {
  assert.ok(isUnchanged(folder("git"), []));
  assert.ok(isUnchanged(folder("chats"), [card(1, "queue")]));
  assert.ok(!isUnchanged(folder("git", 1), []));
  assert.ok(!isUnchanged(folder("looking"), []));
  assert.ok(!isUnchanged(folder("failed"), []));
  for (const column of ["progress", "review", "done"] as const) {
    assert.ok(!isUnchanged(folder("git"), [card(1, column)]), column);
  }
});

test("the app compares as many done cards as the panel shows", () => {
  const source = readFileSync(new URL("../src-tauri/src/panel/office/cards.rs", import.meta.url), "utf8");
  assert.equal(Number(source.match(/const RECENT: usize = (\d+);/)?.[1]), RECENT);
});
