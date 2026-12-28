/**
 * The bots: flat pixel shapes with two white eyes, without an outline.
 *
 * Artwork, covered by assets/LICENSE.md, not by LICENSE.
 *
 * The shape and the color say who the bot is. What it is doing is shown only by
 * its eyes and its motion, see motion.ts.
 */
export const WHITE = "#ffffff";

/** Names match `Color` in src-tauri/src/team.rs. */
export const COLORS = {
  teal: "#1fb5a8",
  red: "#fa4b4b",
  orange: "#f77a28",
  amber: "#f7a71e",
  lime: "#94c23a",
  green: "#34c070",
  azure: "#36b2f0",
  blue: "#2f88f8",
  indigo: "#4257c4",
  iris: "#6c76f4",
  violet: "#8f63f5",
  purple: "#bd50e0",
  pink: "#ee4aa8",
  salmon: "#f98593",
  crimson: "#b03a55",
  brown: "#966b48",
  tan: "#d2b183",
  gray: "#80838a",
};

interface Outline {
  /**
   * Half the width of every row. A shape cannot be lopsided, because every row
   * reaches equally far to both sides of the middle.
   */
  rows: number[];
  /** The row of the middle of the eyes. */
  eyes: number;
}

const mirrored = (top: number[]) => [...top, ...top.toReversed()];
const repeated = (row: number, times: number) => Array<number>(times).fill(row);

/** Names match `Shape` in src-tauri/src/team.rs. */
export const SHAPES = {
  circle: {
    rows: mirrored([4, 6, 8, 9, 10, 11, 12, 12, 13, 13, 14, 14, 14, 14]),
    eyes: 13,
  },
  square: { rows: mirrored([10, 12, 12, ...repeated(13, 10)]), eyes: 12 },
  capsule: { rows: mirrored([10, 12, 13, 14, 15, 15, 16, 16, 16]), eyes: 9 },
  triangle: {
    rows: [2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13, 14, 14, 14, 13],
    eyes: 18,
  },
  hexagon: { rows: mirrored([2, 4, 6, 8, 10, 12, ...repeated(13, 8)]), eyes: 14 },
  cloud: {
    rows: [3, 5, 6, 7, 8, 8, 9, 9, 12, 13, 14, 15, ...repeated(16, 6), 15, 14, 13, 12],
    eyes: 13,
  },
  drop: {
    rows: [1, 1, 2, 2, 3, 3, 4, 4, 5, 6, 7, 8, 9, 10, 10, ...repeated(11, 6), 10, 10, 9, 8, 7, 6, 4],
    eyes: 18,
  },
  rhombus: { rows: mirrored([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]), eyes: 15 },
} satisfies Record<string, Outline>;

/**
 * Drawn anew for small pictures, with fewer and larger pixels. The large ones
 * would lose their form there.
 */
const SMALL_SHAPES: Record<BotShape, Outline> = {
  circle: { rows: mirrored([2, 4, 5, 6, 6, 7, 7]), eyes: 6 },
  square: { rows: mirrored([5, ...repeated(6, 5)]), eyes: 5 },
  capsule: { rows: mirrored([6, 7, 8, 8, 8]), eyes: 5 },
  triangle: { rows: [1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7], eyes: 10 },
  hexagon: { rows: mirrored([1, 3, 5, 7, 7, 7, 7]), eyes: 6 },
  cloud: { rows: [2, 4, 5, 5, 7, 8, 8, 8, 8, 7], eyes: 5 },
  drop: { rows: [1, 1, 2, 2, 3, 4, 5, 6, 6, 6, 6, 5, 4, 2], eyes: 9 },
  rhombus: { rows: mirrored([1, 2, 3, 4, 5, 6, 7]), eyes: 7 },
};

export type BotShape = keyof typeof SHAPES;
export type BotColor = keyof typeof COLORS;

/** How a bot looks. */
export interface Look {
  shape: BotShape;
  color: BotColor;
}

export type Rect = [x: number, y: number, width: number, height: number];

/** The left eye. The right one is its mirror image. */
const EYES = {
  open: [[0, -3, 3, 6]],
  wide: [[-1, -4, 4, 8]],
  low: [[0, 0, 3, 3]],
  small: [[0, -2, 3, 4]],
  shut: [[-1, 0, 5, 2]],
  happy: [[1, -1, 1, 1], [0, 0, 3, 1], [-1, 1, 2, 1], [2, 1, 2, 1]],
  crossed: [
    [-1, -2, 1, 1], [3, -2, 1, 1],
    [0, -1, 1, 1], [2, -1, 1, 1],
    [1, 0, 1, 1],
    [0, 1, 1, 1], [2, 1, 1, 1],
    [-1, 2, 1, 1], [3, 2, 1, 1],
  ],
} satisfies Record<string, Rect[]>;

export type Eyes = keyof typeof EYES;

const SMALL_EYES: Record<Eyes, Rect[]> = {
  open: [[0, -1, 2, 3]],
  wide: [[-1, -2, 3, 4]],
  low: [[0, 0, 2, 2]],
  small: [[0, -1, 2, 2]],
  shut: [[-1, 0, 3, 1]],
  happy: [[0, -1, 1, 1], [-1, 0, 1, 1], [1, 0, 1, 1]],
  crossed: [[-1, -1, 1, 1], [1, -1, 1, 1], [0, 0, 1, 1], [-1, 1, 1, 1], [1, 1, 1, 1]],
};

/** How a bot holds itself, in pixels of the artwork, but not only whole ones. */
export interface Body {
  /** The left eye, as in `EYES`. */
  eyes: readonly Rect[];
  /** Where the eyes look. */
  look: readonly [x: number, y: number];
  dx: number;
  dy: number;
  /** Lower and wider by this many rows, or taller if it is negative. */
  squash: number;
}

/** One way to draw all bots. */
export interface Size {
  /** The width and height of a frame, with room to jump. */
  frame: number;
  /** The first row below the shapes. */
  ground: number;
  /** The width and height of a still picture, without the room to jump. */
  still: number;
  shapes: Record<BotShape, Outline>;
  eyes: Record<Eyes, Rect[]>;
  /** From the middle to the left side of the left eye. */
  apart: number;
  /** How far everybody moves, and how far the eyes do, compared to the large ones. */
  reach: number;
  glance: number;
}

export const LARGE: Size = {
  frame: 40,
  ground: 37,
  still: 32,
  shapes: SHAPES,
  eyes: EYES,
  apart: 5,
  reach: 1,
  glance: 1,
};

export const SMALL: Size = {
  frame: 20,
  ground: 19,
  still: 16,
  shapes: SMALL_SHAPES,
  eyes: SMALL_EYES,
  apart: 3,
  reach: 1 / 2,
  // There is room for one step only.
  glance: 1 / 3,
};

/** Somebody who does nothing at all. */
export function still({ eyes }: Size): Body {
  return { eyes: eyes.open, look: [0, 0], dx: 0, dy: 0, squash: 0 };
}

/**
 * All parts of a picture, in pixels of the screen, with `zoom` of them for every pixel
 * of the artwork. Everything begins and ends at a whole one, so a bot can move by less
 * than a pixel of the artwork and still has sharp edges. The first parts are the body,
 * and the last ones are the eyes.
 */
export function shapeOf(shape: BotShape, body: Body, size: Size, zoom = 1): { body: Rect[]; eyes: Rect[] } {
  const whole = (value: number) => Math.round(value * zoom);
  const { rows, eyes: middle } = size.shapes[shape];
  const squash = whole(body.squash);
  const wider = whole(Math.max(body.squash, 0) / 2);
  const dx = whole(body.dx);
  const center = whole(size.frame / 2);
  const top = whole(size.ground) + whole(body.dy) - rows.length * zoom + squash;

  const parts: Rect[] = [];
  let y = top;
  /** What still has to go. Only in the middle, so that the edges keep their form. */
  let less = Math.max(squash, 0);
  rows.forEach((half, row) => {
    let height = zoom;
    if (row === middle) height += Math.max(-squash, 0);
    if (row >= middle) {
      const gone = Math.min(less, height);
      less -= gone;
      height -= gone;
    }
    if (height === 0) return;
    const reach = half * zoom + wider;
    const last = parts.at(-1);
    if (last?.[2] === 2 * reach) last[3] += height;
    else parts.push([center + dx - reach, y, 2 * reach, height]);
    y += height;
  });

  const eyeX = dx + whole(body.look[0]);
  const eyeY = top + middle * zoom - Math.floor(Math.max(squash, 0) / 2) + whole(body.look[1]);
  const eyes = body.eyes.flatMap(([x, y, width, height]): Rect[] => {
    const [w, h] = [Math.max(1, whole(width)), Math.max(1, whole(height))];
    const left = whole(size.frame / 2 - size.apart + x);
    return [left, whole(size.frame) - left - w].map((x) => [x + eyeX, eyeY + whole(y), w, h]);
  });
  // Near a slope, the eyes cannot look as far to the side.
  let out = 0;
  for (const [x, y, w, h] of eyes) {
    for (const [left, top, across, down] of parts) {
      if (top > y + h || top + down < y) continue;
      const edge = top < y + h && top + down > y ? 1 : 0;
      const [over, under] = [x + w + edge - left - across, left + edge - x];
      if (over > 0) out = Math.max(out, over);
      else if (under > 0) out = Math.min(out, -under);
    }
  }
  return { body: parts, eyes: eyes.map(([x, ...rest]) => [x - out, ...rest]) };
}
