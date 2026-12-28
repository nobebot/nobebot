import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { inflateSync } from "node:zlib";

import { draw, drawAvatar, drawForMac, drawSocialPreview, MAC, SMALL_MAC, THEME, WINDOW, WINDOWS, type Picture } from "../scripts/icons.ts";

const read = (path: string) => readFileSync(new URL(`../${path}`, import.meta.url));
const ICONS = "assets/icons/";

/** Only for files that scripts/icons.ts has written. Compressing may differ between versions of Node. */
function decode(png: Buffer): Picture {
  const [width, height] = [png.readUInt32BE(16), png.readUInt32BE(20)];
  // The header takes 33 bytes, then there is the length and the name of the only other part.
  const rows = inflateSync(png.subarray(41, 41 + png.readUInt32BE(33)));
  const pixels = new Uint8Array(width * height * 4);
  const row = width * 4;
  for (let y = 0; y < height; y++) pixels.set(rows.subarray(y * (row + 1) + 1, (y + 1) * (row + 1)), y * row);
  return { width, height, pixels };
}

function assertSame(png: Buffer, expected: Picture, name: string): void {
  const { width, height, pixels } = decode(png);
  assert.deepEqual([width, height], [expected.width, expected.height], name);
  assert.ok(Buffer.from(pixels).equals(expected.pixels), `${name} is not up to date, run "npm run icons"`);
}

test("at 16 pixels, the logo is exactly as it is drawn", () => {
  const { pixels } = draw(16);
  const rows = Array.from({ length: 16 }, (_, y) =>
    Array.from({ length: 16 }, (_, x) => (pixels[(y * 16 + x) * 4] === 255 ? "#" : ".")).join(""),
  );
  const side = [".##..........##.", ".##..........##."];
  const eyes = Array<string>(4).fill(".##..##..##..##.");
  const [top, arm] = ["..###......###..", ".####......####."];
  assert.deepEqual(rows, ["................", "................", top, arm, ...side, ...eyes, ...side, arm, top, "................", "................"]);
});

test("in every size, only the round corners are smooth", () => {
  for (const size of new Set([...THEME, ...WINDOW, ...WINDOWS])) {
    const { pixels } = draw(size);
    const corner = Math.ceil((3.5 * size) / 16);
    for (let index = 0; index < size * size; index++) {
      const [x, y] = [index % size, Math.floor(index / size)];
      const [red, , , opacity] = pixels.subarray(index * 4, index * 4 + 4);
      assert.ok(red === 17 || red === 255, `${size}: a gray pixel at ${x}, ${y}`);
      const isCorner = [x, y].every((at) => at < corner || at >= size - corner);
      assert.ok(opacity === 255 || isCorner, `${size}: a faint pixel at ${x}, ${y}`);
      // The halves are the same.
      for (const twin of [y * size + size - 1 - x, (size - 1 - y) * size + x]) assert.equal(red, pixels[twin * 4], `${size}`);
    }
  }
});

test("the files are drawn from the logo", () => {
  for (const size of [...THEME, ...WINDOW]) assertSame(read(`${ICONS}${size}x${size}.png`), draw(size), `${size}x${size}.png`);
  assert.equal(readdirSync(new URL(`../${ICONS}`, import.meta.url)).length, THEME.length + WINDOW.length + 2);
  assertSame(read("assets/github/avatar.png"), drawAvatar(), "avatar.png");
  assertSame(read("assets/github/social-preview.png"), drawSocialPreview(), "social-preview.png");
});

test("the icon for Windows has all its sizes", () => {
  const ico = read(`${ICONS}icon.ico`);
  assert.equal(ico.readUInt16LE(4), WINDOWS.length);
  WINDOWS.forEach((size, index) => {
    const at = 6 + 16 * index;
    assert.equal(ico[at]! || 256, size);
    const place = ico.readUInt32LE(at + 12);
    assertSame(ico.subarray(place, place + ico.readUInt32LE(at + 8)), draw(size), `icon.ico at ${size}`);
  });
});

test("the icon for macOS has all its sizes", () => {
  const icns = read(`${ICONS}icon.icns`);
  assert.equal(icns.readUInt32BE(4), icns.length);
  const parts = new Map<string, Buffer>();
  for (let at = 8; at < icns.length; at += icns.readUInt32BE(at + 4)) {
    parts.set(icns.toString("latin1", at, at + 4), icns.subarray(at + 8, at + icns.readUInt32BE(at + 4)));
  }
  for (const [name, size] of Object.entries(MAC)) assertSame(parts.get(name)!, drawForMac(size), name);
  for (const [name, [mask, size]] of Object.entries(SMALL_MAC)) {
    const { pixels } = drawForMac(size);
    assert.ok(parts.get(name));
    assert.ok(parts.get(mask)!.equals(pixels.filter((_, at) => at % 4 === 3)), mask);
  }
});

test("on Linux, the installers and the windows get every size", () => {
  const { bundle } = JSON.parse(read("src-tauri/tauri.conf.json").toString()) as { bundle: { icon: string[] } };
  const pngs = bundle.icon.filter((path) => path.endsWith(".png"));
  assert.deepEqual(pngs, THEME.map((size) => `../${ICONS}${size}x${size}.png`));

  const [, list] = /icons!\(([\d,\s]+)\)/.exec(read("src-tauri/src/window_icon.rs").toString())!;
  const sizes = list!.split(",").map(Number);
  const wanted = [...THEME, ...WINDOW].filter((size) => size <= 128 || size === 256).sort((a, b) => a - b);
  assert.deepEqual(sizes, wanted);
  // GTK leaves out what is beyond that. Every picture also has its width and height.
  assert.ok(sizes.reduce((sum, size) => sum + size ** 2 + 2, 0) <= 512 ** 2);
});
