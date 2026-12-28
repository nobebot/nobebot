import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import { LONGEST, MOVES } from "../src/panel/icon-moves.ts";
import { ICONS, type IconName } from "../src/panel/icon-set.ts";

const read = (path: string) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const names = Object.keys(ICONS) as IconName[];

test("every icon has something to draw", () => {
  for (const name of names) {
    assert.ok(ICONS[name].length > 0, name);
    // The style sheets give them their color.
    for (const [, { stroke, fill }] of ICONS[name]) assert.ok(!stroke && (!fill || fill === "currentColor"), name);
  }
});

test("every icon moves once, and not for long", () => {
  for (const name of names) {
    assert.ok(MOVES[name].length > 0, name);
    for (const { duration, delay = 0, parts = [], frames } of MOVES[name]) {
      assert.ok(duration + delay <= LONGEST, `${name}: ${duration + delay} ms`);
      assert.ok(frames.length > 1, name);
      for (const part of parts) assert.ok(ICONS[name][part], `${name} has no part ${part}`);
    }
  }
});

test("icons look as before in the end", () => {
  // These look the same after half a turn.
  const turned: Partial<Record<IconName, string>> = { plus: "180deg", again: "180deg" };
  for (const name of names) {
    for (const { parts, frames } of MOVES[name]) {
      const { translate = "0 0", rotate = "0deg", scale = "1", strokeDasharray = "1 1", transform, opacity = 1 } = frames.at(-1)!;
      assert.ok(["0 0", "0px 0px"].includes(String(translate)), name);
      assert.equal(rotate, turned[name] ?? "0deg", name);
      assert.equal(scale, "1", name);
      assert.equal(strokeDasharray, "1 1", name);
      // What is only seen during the movement is hidden again.
      const isHidden = parts?.every((part) => ICONS[name][part]![1].opacity === 0) ?? false;
      if (frames.some((frame) => "opacity" in frame)) assert.equal(opacity, isHidden ? 0 : 1, name);
      assert.ok(!transform || isHidden, name);
    }
  }
});

test("only the bots are made of pixels", () => {
  for (const path of ["src/palette.css", "src/panel/panel.css", "src/dock/dock.css"]) {
    const css = read(path).replace(/\/\*[^]*?\*\//g, "");
    assert.doesNotMatch(css, /polygon\(/, path);
    for (const [, selector] of css.matchAll(/([^{}]*)\{[^{}]*image-rendering: pixelated/g)) assert.match(selector!, /canvas/, path);
  }
});
