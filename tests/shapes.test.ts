import assert from "node:assert/strict";
import { test } from "node:test";

import { Motion, type Act } from "../assets/motion.ts";
import { LARGE, SHAPES, shapeOf, SMALL, still, type BotShape, type Rect } from "../assets/shapes.ts";

const shapes = Object.keys(SHAPES) as BotShape[];
/** Everybody, in both sizes. */
const bots = Object.entries({ LARGE, SMALL }).flatMap(([name, size]) =>
  shapes.map((shape) => ({ shape, size, bot: `${name} ${shape}` })),
);
const states = ["idle", "sleeping", "reading", "writing", "testing", "waiting", "error", "success"] as const;
const acts: Act[] = [...states, "glad", "upset"];
/** The same luck in every run. */
function luck(seed: number): () => number {
  return () => {
    seed = (seed * 16807) % 2147483647;
    return seed / 2147483647;
  };
}

/** What a bot does in the first seconds after it was idle. */
function* film(size: typeof LARGE, act: Act, seconds = 20, seed = 7) {
  const motion = new Motion(size, 0, () => false, luck(seed));
  motion.at(500);
  motion.play(act, 500);
  for (let now = 500; now < 1000 * seconds; now += 1000 / 30) yield { now, body: motion.at(now) };
}

const isInside = ([x, y, width, height]: Rect, all: Rect[]): boolean => {
  let area = 0;
  for (const [left, top, w, h] of all) {
    const across = Math.min(x + width, left + w) - Math.max(x, left);
    const down = Math.min(y + height, top + h) - Math.max(y, top);
    area += Math.max(0, across) * Math.max(0, down);
  }
  return area === width * height;
};

test("every shape is symmetrical", () => {
  for (const { shape, size, bot } of bots) {
    const { body, eyes } = shapeOf(shape, still(size), size, 3);
    const mirrored = (parts: Rect[]) => parts.map(([x, y, w, h]) => [3 * size.frame - x - w, y, w, h].join()).sort();
    for (const parts of [body, eyes]) assert.deepEqual(mirrored(parts), parts.map((part) => part.join()).sort(), bot);
  }
});

test("everything is sharp, nothing is cut off, and the eyes stay inside", () => {
  for (const { shape, size, bot } of bots) {
    for (const act of acts) {
      for (const { now, body } of film(size, act)) {
        for (const zoom of [1, 2, 3]) {
          const parts = shapeOf(shape, body, size, zoom);
          const label = `${bot} ${act} ${Math.round(now)} ms, ${zoom}x`;
          for (const [x, y, width, height] of [...parts.body, ...parts.eyes]) {
            assert.ok([x, y, width, height].every(Number.isInteger), `${label}: not at whole pixels`);
            const end = zoom * size.frame;
            assert.ok(x >= 0 && y >= 0 && x + width <= end && y + height <= end, `${label}: cut off`);
          }
          for (const [x, y, width, height] of parts.eyes) {
            const isIn =
              isInside([x - 1, y, width + 2, height], parts.body) && isInside([x, y - 1, width, height + 2], parts.body);
            assert.ok(isIn, `${label}: the eye is at the edge`);
          }
        }
      }
    }
  }
});

test("nobody jumps from one pose to the next, also when the state changes", () => {
  for (const act of acts) {
    let last = { dx: 0, dy: 0, squash: 0 };
    for (const { now, body } of film(LARGE, act)) {
      const step = Math.max(
        Math.abs(body.dx - last.dx),
        Math.abs(body.dy - last.dy),
        Math.abs(body.squash - last.squash),
      );
      assert.ok(now === 500 || step <= 3, `${act} ${Math.round(now)} ms: ${step} rows at once`);
      last = body;
    }
  }
});

test("the states differ in what they do", () => {
  const seen = new Set(states.map((state) => JSON.stringify([...film(LARGE, state, 5)].map(({ body }) => body))));
  assert.equal(seen.size, states.length);
});

test("two bots with the same state do not move alike", () => {
  const [one, other] = [3, 4].map((seed) => [...film(SMALL, "idle", 20, seed)].map(({ body }) => body));
  const same = one!.filter((body, index) => JSON.stringify(body) === JSON.stringify(other![index]));
  assert.ok(same.length < one!.length / 10);
});

test("whoever stands aside only has times of its own for blinking", () => {
  const motion = new Motion(SMALL, 0, () => true, luck(7));
  let blinks = 0;
  let wasQuick = false;
  for (let now = 0; now < 60_000; now += 10) {
    const { eyes } = motion.at(now);
    const { at, isQuick } = motion.next(now, true);
    if (isQuick && !wasQuick) blinks += 1;
    wasQuick = isQuick;
    // Eyes that are not open are on their way, and somebody has to draw them.
    if (eyes !== SMALL.eyes.open && !isQuick) assert.fail(`The eyes stay as they are at ${now}`);
    if (!isQuick) assert.ok(at > now && at !== Infinity);
  }
  assert.ok(blinks > 5 && blinks < 40, `${blinks} blinks`);
});

test("with less motion, only the eyes move", () => {
  for (const act of acts) {
    const motion = new Motion(SMALL, 0, () => true, luck(7));
    motion.play(act, 0);
    for (let now = 0; now < 10_000; now += 50) {
      const { dx, dy, squash } = motion.at(now);
      assert.deepEqual([dx, dy, squash], [0, 0, 0], act);
    }
  }
});

test("the small bots differ from each other", () => {
  const rows = shapes.map((shape) => JSON.stringify(SMALL.shapes[shape].rows));
  assert.equal(new Set(rows).size, shapes.length);
  // Without the room to jump, nothing may be cut off either.
  for (const shape of shapes) {
    const { rows } = SMALL.shapes[shape];
    assert.ok(rows.length <= SMALL.still && 2 * Math.max(...rows) <= SMALL.still, shape);
  }
});
