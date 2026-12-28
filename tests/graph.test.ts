import assert from "node:assert/strict";
import { test } from "node:test";

import { arrange, type GraphNode } from "../src/panel/graph.ts";

/** "id: parents", with a star for the main branch. */
const nodes = (...lines: string[]): GraphNode[] =>
  lines.map((line) => {
    const [name, parents = ""] = line.split(":");
    return { id: name!.replace("*", ""), isMain: name!.startsWith("*"), parents: parents.split(" ").filter(Boolean) };
  });
const lanes = (list: GraphNode[]) => arrange(list).rows.map(({ lane }) => lane);

test("a straight line needs one lane", () => {
  const { rows, lanes } = arrange(nodes("*c: b", "*b: a", "*a"));
  assert.equal(lanes, 1);
  assert.deepEqual(rows, [
    { lane: 0, above: [], past: [], below: [0] },
    { lane: 0, above: [0], past: [], below: [0] },
    { lane: 0, above: [0], past: [], below: [] },
  ]);
});

test("a branch leaves main, and comes back with a merge", () => {
  const { rows, lanes } = arrange(nodes("*m: b s", "s: a", "*b: a", "*a"));
  assert.equal(lanes, 2);
  assert.deepEqual(rows[0], { lane: 0, above: [], past: [], below: [0, 1] });
  assert.deepEqual(rows[1], { lane: 1, above: [1], past: [0], below: [1] });
  // The lane goes on to the commit that the branch comes from.
  assert.deepEqual(rows[2], { lane: 0, above: [0], past: [1], below: [0] });
  assert.deepEqual(rows[3], { lane: 0, above: [0, 1], past: [], below: [] });
});

test("main stays at the edge, even if the work on a card is the first parent", () => {
  // The app merges main into the branch of the card, and then main moves there.
  const { rows } = arrange(nodes("*m: card old", "card: a", "*old: a", "*a"));
  assert.deepEqual(rows[0]!.below, [1, 0]);
  assert.deepEqual(rows.map(({ lane }) => lane), [0, 1, 0, 0]);
});

test("what is newer than main does not take its place", () => {
  assert.deepEqual(lanes(nodes("x: b", "y: b", "*b: a", "*a")), [1, 2, 0, 0]);
});

test("a merge joins a line that is there already", () => {
  const { rows, lanes } = arrange(nodes("*c: b", "x: s b", "s: a", "*b: a", "*a"));
  assert.deepEqual(rows[1], { lane: 1, above: [], past: [0], below: [1, 0] });
  assert.equal(lanes, 2);
});

test("lanes are used again", () => {
  const list = nodes("*g: f s", "s: f", "*f: e t", "t: e", "*e");
  assert.equal(arrange(list).lanes, 2);
});

test("lines go on where the list ends", () => {
  const { rows } = arrange(nodes("*c: b", "s: a"));
  assert.deepEqual(rows[1], { lane: 1, above: [], past: [0], below: [1] });
});

test("without a main branch, everything begins at the edge", () => {
  assert.deepEqual(lanes(nodes("b: a", "a")), [0, 0]);
  assert.deepEqual(arrange([]), { rows: [], lanes: 0, hasMain: false });
});

test("two histories that have nothing in common", () => {
  const list = nodes("*b: a", "o", "*a");
  assert.deepEqual(lanes(list), [0, 1, 0]);
});

test("every line that begins also ends, in a big history", () => {
  const list: GraphNode[] = [];
  for (let id = 20_000; id > 0; id -= 1) {
    const parents = [id - 1, id % 7 === 0 ? id - 5 : 0].filter((parent) => parent > 0);
    list.push({ id: String(id), isMain: false, parents: [...new Set(parents)].map(String) });
  }
  const start = performance.now();
  const { rows, lanes } = arrange(list);
  assert.ok(performance.now() - start < 1000);
  assert.ok(lanes < 5, String(lanes));
  let open: number[] = [];
  for (const { above, past, below } of rows) {
    assert.deepEqual([...above, ...past].sort(), open);
    open = [...new Set([...past, ...below])].sort();
  }
  assert.deepEqual(open, []);
});
