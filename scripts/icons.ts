/**
 * Draws all pictures of the logo from assets/logo.svg: the icons of the app in assets/icons,
 * and the pictures for GitHub in assets/github.
 *
 *   npm run icons    after changing the logo or the sizes
 *
 * The logo is made of pixels, 16 in a row. Scaling it to anything but a multiple of that would
 * blur its edges, so every size has them on whole pixels of its own, see `fit`.
 */
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { crc32, deflateSync } from "node:zlib";

type Point = [x: number, y: number];
/** Red, green and blue, from 0 to 255 each. */
type Color = [number, number, number];

export interface Picture {
  width: number;
  height: number;
  /** Red, green, blue and opacity of every pixel. */
  pixels: Uint8Array;
}

const ASSETS = join(import.meta.dirname, "../assets");

/** The folders that the themes of Linux have for icons, see `bundle.icon` in tauri.conf.json. */
export const THEME = [16, 22, 24, 32, 36, 48, 64, 72, 96, 128, 192, 256, 512];
/** What else a taskbar may want from a window on Linux, see src-tauri/src/window_icon.rs. */
export const WINDOW = [20, 28, 30, 40, 44];
/** What Windows shows in lists, in the taskbar and on the desktop, at 100 % to 300 %. */
export const WINDOWS = [16, 20, 24, 28, 30, 32, 36, 40, 42, 44, 48, 56, 60, 64, 72, 80, 96, 128, 256];
/** The parts of an .icns that are PNG files. */
export const MAC = { ic07: 128, ic08: 256, ic09: 512, ic10: 1024, ic11: 32, ic12: 64, ic13: 256, ic14: 512 };
/** Its small parts have colors and opacity apart from each other. */
export const SMALL_MAC = { is32: ["s8mk", 16], il32: ["l8mk", 32] } as const;

/** How many pixels the drawing has in a row. */
const GRID = 16;
/** From where to where the lines and the eyes go in the drawing. All are equally thick. */
const LINES = { x: [[1, 3], [5, 7]], y: [[2, 4]] } as const;
/** The step at the corners of the brackets. */
const STEP = { x: [1, 2], y: [2, 3] } as const;

const logo = readLogo(readFileSync(join(ASSETS, "logo.svg"), "utf8"));

/** Knows just as much of SVG as the logo needs, and stops at anything else. */
function readLogo(svg: string) {
  const color = 'fill="#([0-9a-f]{6})"';
  const parts = new RegExp(
    `^<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${GRID} ${GRID}">` +
      `<rect width="${GRID}" height="${GRID}" rx="([\\d.]+)" ${color}/>` +
      `<path ${color} shape-rendering="crispEdges" d="([^"]+)"/></svg>$`,
  ).exec(svg.trim());
  if (!parts) throw new Error("assets/logo.svg is not what scripts/icons.ts can read");
  const [, round, tile, lines, path] = parts as string[] as [string, string, string, string, string];
  return { round: Number(round), tile: readColor(tile), lines: readColor(lines), shapes: readPath(path) };
}

function readColor(hex: string): Color {
  return [0, 2, 4].map((start) => parseInt(hex.slice(start, start + 2), 16)) as Color;
}

/** Shapes whose edges are all level or upright. */
function readPath(path: string): Point[][] {
  const shapes: Point[][] = [];
  let [x, y] = [0, 0];
  for (const [, command, rest] of path.matchAll(/([a-z])([^a-z]*)/gi)) {
    const [first = 0, second = 0] = (rest!.match(/-?[\d.]+/g) ?? []).map(Number);
    if (command === "z") continue;
    if (command === "M") {
      [x, y] = [first, second];
      shapes.push([]);
    } else if (command === "h") x += first;
    else if (command === "H") x = first;
    else if (command === "v") y += first;
    else if (command === "V") y = first;
    else throw new Error(`assets/logo.svg has "${command}" in its path, which scripts/icons.ts cannot read`);
    shapes.at(-1)!.push([x, y]);
  }
  return shapes;
}

/** Where the edges of the drawing are in a picture, by where they are in the drawing. */
type Edges = Map<number, number>;

/**
 * Finds whole pixels for all edges, as close as possible to where scaling would put them. Both
 * halves stay the same, all lines equally thick, and a step takes no more than half of a line.
 */
function fit(size: number): { x: Edges; y: Edges } {
  const unit = size / GRID;
  let best: { x: Edges; y: Edges } | undefined;
  let least = Infinity;
  const all = { x: choices("x", unit), y: choices("y", unit) };
  for (const x of all.x) {
    const [line, step] = [length(x, LINES.x[0]), length(x, STEP.x)];
    if (LINES.x.some((other) => length(x, other) !== line) || step * 2 > line) continue;
    for (const y of all.y) {
      if (LINES.y.some((other) => length(y, other) !== line) || length(y, STEP.y) !== step) continue;
      const distance = error(x, unit) + error(y, unit);
      if (distance < least) [best, least] = [{ x, y }, distance];
    }
  }
  if (!best) throw new Error(`the logo does not fit into ${size} pixels`);
  return best;
}

/** Every way to round the edges of one direction, up or down. */
function choices(direction: "x" | "y", unit: number): Edges[] {
  const places = logo.shapes.flat().map(([x, y]) => (direction === "x" ? x : y));
  const half = [...new Set(places)].filter((place) => place < GRID / 2).sort((a, b) => a - b);
  let all: Edges[] = [new Map([[0, 0]])];
  for (const place of half) {
    const near = new Set([Math.floor(place * unit), Math.ceil(place * unit)]);
    all = all.flatMap((edges) => [...near].map((pixel) => new Map(edges).set(place, pixel)));
  }
  for (const edges of all) for (const [place, pixel] of [...edges].reverse()) edges.set(GRID - place, GRID * unit - pixel);
  return all.filter((edges) => [...edges.values()].every((pixel, index, pixels) => index === 0 || pixel > pixels[index - 1]!));
}

function length(edges: Edges, [from, to]: readonly [number, number]): number {
  return edges.get(to)! - edges.get(from)!;
}

/** How far the edges are from where they belong, and how much the room between them differs. */
function error(edges: Edges, unit: number): number {
  let [sum, before] = [0, 0];
  for (const [place, pixel] of edges) {
    const off = pixel - place * unit;
    sum += off ** 2 + (off - before) ** 2;
    before = off;
  }
  return sum;
}

/** The logo in a square of `size` pixels, with a margin around it if it is smaller. */
export function draw(size: number, side = size): Picture {
  const picture = blank(size, size);
  put(picture, side, (size - side) / 2, (size - side) / 2);
  return picture;
}

function blank(width: number, height: number, color?: Color): Picture {
  const pixels = new Uint8Array(width * height * 4);
  if (color) for (let at = 0; at < pixels.length; at += 4) pixels.set([...color, 255], at);
  return { width, height, pixels };
}

function put(picture: Picture, side: number, left: number, top: number, hasTile = true): void {
  const { x: across, y: down } = fit(side);
  const shapes = logo.shapes.map((shape) => shape.map(([x, y]): Point => [across.get(x)!, down.get(y)!]));
  for (let y = 0; y < side; y++) {
    for (let x = 0; x < side; x++) {
      const at = ((top + y) * picture.width + left + x) * 4;
      if (shapes.some((shape) => isInside(shape, x + 0.5, y + 0.5))) picture.pixels.set([...logo.lines, 255], at);
      else if (hasTile) blend(picture.pixels, at, logo.tile, cover(x, y, side));
    }
  }
}

function isInside(shape: Point[], x: number, y: number): boolean {
  let inside = false;
  for (let index = 0; index < shape.length; index++) {
    const [from, to] = [shape[index]!, shape[(index + 1) % shape.length]!];
    // Only upright edges on the right count.
    if (from[1] > y !== to[1] > y && from[0] > x) inside = !inside;
  }
  return inside;
}

/** How much of a pixel the tile covers. Only its round corners are not on whole pixels. */
function cover(x: number, y: number, side: number): number {
  const round = (logo.round * side) / GRID;
  // How far the pixel is into a corner, which is the same for all four.
  const [dx, dy] = [round - Math.min(x, side - 1 - x), round - Math.min(y, side - 1 - y)];
  if (dx <= 0 || dy <= 0 || dx ** 2 + dy ** 2 <= round ** 2) return 1;
  const parts = 16;
  let hits = 0;
  for (let across = 0.5; across < parts; across++) {
    for (let down = 0.5; down < parts; down++) {
      const [px, py] = [Math.max(dx - across / parts, 0), Math.max(dy - down / parts, 0)];
      if (px ** 2 + py ** 2 <= round ** 2) hits++;
    }
  }
  return hits / parts ** 2;
}

/** What is below is either clear or cannot be seen through. */
function blend(pixels: Uint8Array, at: number, color: Color, share: number): void {
  if (pixels[at + 3] === 0) pixels.set([...color, Math.round(share * 255)], at);
  else for (let index = 0; index < 3; index++) pixels[at + index] = Math.round(pixels[at + index]! * (1 - share) + color[index]! * share);
}

/** GitHub cuts a circle out of it, so the edge has the color of the tile, and nothing is close to it. */
export function drawAvatar(): Picture {
  const pixel = 50;
  const [size, side] = [20 * pixel, GRID * pixel];
  const picture = blank(size, size, logo.tile);
  put(picture, side, (size - side) / 2, (size - side) / 2, false);
  return picture;
}

/** The size that GitHub recommends. Some places cut off the edge. */
export function drawSocialPreview(): Picture {
  const [width, height, side] = [1280, 640, GRID * 20];
  const picture = blank(width, height, logo.lines);
  put(picture, side, (width - side) / 2, (height - side) / 2);
  return picture;
}

/** macOS expects a margin around the icon, which then is as big as the others: 824 of 1024 pixels. */
export function drawForMac(size: number): Picture {
  // At 16 pixels, there would be no room between the lines.
  return draw(size, Math.max(2 * Math.round((size * 824) / 1024 / 2), 14));
}

function png({ width, height, pixels }: Picture): Buffer {
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  // 8 bits for each of red, green, blue and opacity.
  header.set([8, 6], 8);
  const rows = Buffer.alloc(height * (width * 4 + 1));
  for (let y = 0; y < height; y++) rows.set(pixels.subarray(y * width * 4, (y + 1) * width * 4), y * (width * 4 + 1) + 1);
  const parts = [chunk("IHDR", header), chunk("IDAT", deflateSync(rows, { level: 9 })), chunk("IEND", Buffer.alloc(0))];
  return Buffer.concat([Buffer.from("\x89PNG\r\n\x1a\n", "latin1"), ...parts]);
}

function chunk(name: string, content: Buffer): Buffer {
  const [length, sum] = [Buffer.alloc(4), Buffer.alloc(4)];
  const named = Buffer.concat([Buffer.from(name, "latin1"), content]);
  length.writeUInt32BE(content.length);
  sum.writeUInt32BE(crc32(named));
  return Buffer.concat([length, named, sum]);
}

function ico(sizes: number[]): Buffer {
  const pictures = sizes.map((size) => png(draw(size)));
  const header = Buffer.alloc(6 + 16 * sizes.length);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(sizes.length, 4);
  let place = header.length;
  sizes.forEach((size, index) => {
    const at = 6 + 16 * index;
    // There, 0 stands for 256.
    header.set([size % 256, size % 256], at);
    header.writeUInt16LE(1, at + 4);
    header.writeUInt16LE(32, at + 6);
    header.writeUInt32LE(pictures[index]!.length, at + 8);
    header.writeUInt32LE(place, at + 12);
    place += pictures[index]!.length;
  });
  return Buffer.concat([header, ...pictures]);
}

function icns(): Buffer {
  const parts: Buffer[] = [];
  const add = (name: string, content: Buffer) => {
    const header = Buffer.from(`${name}\0\0\0\0`, "latin1");
    header.writeUInt32BE(content.length + 8, 4);
    parts.push(header, content);
  };
  for (const [name, [mask, size]] of Object.entries(SMALL_MAC)) {
    const { pixels } = drawForMac(size);
    const channel = (index: number) => Buffer.from(pixels.filter((_, at) => at % 4 === index));
    add(name, Buffer.concat([0, 1, 2].map((index) => unpacked(channel(index)))));
    add(mask, channel(3));
  }
  for (const [name, size] of Object.entries(MAC)) add(name, png(drawForMac(size)));
  const header = Buffer.from("icns\0\0\0\0", "latin1");
  header.writeUInt32BE(Buffer.concat(parts).length + 8, 4);
  return Buffer.concat([header, ...parts]);
}

/** These bytes have to be packed. This says for up to 128 of them that they follow as they are. */
function unpacked(bytes: Buffer): Buffer {
  const parts: Buffer[] = [];
  for (let at = 0; at < bytes.length; at += 128) {
    const part = bytes.subarray(at, at + 128);
    parts.push(Buffer.from([part.length - 1]), part);
  }
  return Buffer.concat(parts);
}

if (import.meta.main) {
  const write = (folder: string, files: Record<string, Buffer>) => {
    rmSync(join(ASSETS, folder), { recursive: true, force: true });
    mkdirSync(join(ASSETS, folder));
    for (const [name, content] of Object.entries(files)) writeFileSync(join(ASSETS, folder, name), content);
  };
  const sizes = [...THEME, ...WINDOW];
  write("icons", {
    ...Object.fromEntries(sizes.map((size) => [`${size}x${size}.png`, png(draw(size))])),
    "icon.ico": ico(WINDOWS),
    "icon.icns": icns(),
  });
  write("github", { "avatar.png": png(drawAvatar()), "social-preview.png": png(drawSocialPreview()) });
}
