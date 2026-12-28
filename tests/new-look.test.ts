import assert from "node:assert/strict";
import { test } from "node:test";

import { COLORS, SHAPES, type Look } from "../assets/shapes.ts";
import { newLook } from "../src/new-look.ts";

const choice = { shapes: Object.keys(SHAPES) as Look["shape"][], colors: COLORS };
/** The first team, see `Bot::new` in src-tauri/src/team.rs. */
const first: Look[] = [
  { shape: "circle", color: "violet" },
  { shape: "square", color: "amber" },
  { shape: "triangle", color: "teal" },
  { shape: "hexagon", color: "green" },
];

function grow(count: number): Look[] {
  const team = [...first];
  while (team.length < count) team.push(newLook(team, choice));
  return team;
}

test("nobody looks like somebody else, as long as that is possible", () => {
  const all = choice.shapes.length * Object.keys(COLORS).length;
  // One of them stands for everybody outside of the panel.
  const team = grow(all - 1);
  assert.equal(new Set(team.map(({ shape, color }) => `${shape} ${color}`)).size, all - 1);
  // And it goes on after that.
  assert.ok(grow(all + 5).at(-1));
});

test("no color comes twice while there are others", () => {
  const colors = Object.keys(COLORS).length;
  assert.equal(new Set(grow(colors - 1).map(({ color }) => color)).size, colors - 1);
  const shapes = choice.shapes.length;
  assert.equal(new Set(grow(shapes).map(({ shape }) => shape)).size, shapes);
});

test("neighbours have another color and another shape", () => {
  const team = grow(60);
  for (const [index, look] of team.entries()) {
    for (const other of team.slice(Math.max(0, index - 3), index)) {
      assert.ok(look.color !== other.color && look.shape !== other.shape, `bot ${index + 1}`);
    }
  }
});
