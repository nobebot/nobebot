import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const read = (path: string) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const css = ["src/palette.css", "src/panel/panel.css", "src/dock/dock.css"]
  .map((path) => read(path).replace(/\/\*[^]*?\*\//g, ""))
  .join("\n");
const root = css.match(/:root \{[^}]*\}/)![0];
const palette = new Map([...root.matchAll(/--([a-z]+): (#[0-9a-f]{6});/g)].map(([, name, value]) => [name!, value!]));

const channels = (name: string) => [1, 3, 5].map((at) => parseInt(palette.get(name)!.slice(at, at + 2), 16));

function contrast(a: string, b: string): number {
  const [light, dark] = [a, b]
    .map((name) => {
      const [red, green, blue] = channels(name).map((channel) => {
        const value = channel / 255;
        return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
      }) as [number, number, number];
      return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
    })
    .sort((x, y) => y - x) as [number, number];
  return (light + 0.05) / (dark + 0.05);
}

test("the style sheets take every color from the palette", () => {
  const colors = /#[0-9a-f]{3,8}\b(?=[^{}]*;)|\b(?:rgba?|hsla?|oklch|oklab|lab|lch)\(|: ?(?:white|black|red|green|yellow|orange)\b/gi;
  assert.deepEqual(css.replace(root, "").match(colors) ?? [], []);
  for (const [, name] of css.matchAll(/var\(--([a-z]+)\)/g)) {
    // The color of a bot comes from its row, see figure.ts.
    if (name !== "bot") assert.ok(css.includes(`--${name}:`), `--${name} is not defined`);
  }
});

test("surfaces and texts are gray", () => {
  for (const name of ["back", "panel", "card", "raised", "line", "text", "soft", "dim", "accent", "pressed", "ink"]) {
    const all = channels(name);
    assert.ok(Math.max(...all) - Math.min(...all) <= 8, name);
  }
});

test("every text can be read on every surface", () => {
  for (const surface of ["back", "panel", "card", "raised"]) {
    for (const text of ["text", "soft", "dim", "accent", "good", "warn", "bad"]) {
      assert.ok(contrast(text, surface) >= 4.5, `${text} on ${surface}: ${contrast(text, surface)}`);
    }
  }
  for (const surface of ["accent", "pressed", "bad"]) assert.ok(contrast("ink", surface) >= 4.5, surface);
});

test("a switch that is on does not look like one that is off", () => {
  assert.ok(contrast("accent", "line") >= 7);
  // The knob on its track.
  assert.ok(contrast("ink", "accent") >= 4.5);
  assert.ok(contrast("dim", "line") >= 3);
});

test("the window has the color of the page before that is loaded", () => {
  const color = read("src-tauri/src/panel/mod.rs").match(/BACKGROUND: Color = Color\(0x(..), 0x(..), 0x(..)/)!;
  assert.equal(`#${color.slice(1, 4).join("")}`, palette.get("back"));
});

test("the title bar on Linux takes its colors from the palette", () => {
  const colors = [...read("src-tauri/src/title_bar.rs").matchAll(/#[0-9a-f]{6}\b/g)].map(([color]) => color);
  assert.ok(colors.length > 0);
  for (const color of colors) assert.ok([...palette.values()].includes(color), color);
});
