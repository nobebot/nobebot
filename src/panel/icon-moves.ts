import type { IconName } from "./icon-set";

// Most of these movements are based on lucide-animated by pqoqubbw, under the MIT license
// (https://github.com/pqoqubbw/icons). There, they are for React. See docs/third-party.md.

/** What some parts of an icon do when the mouse gets to it. They end as they are at rest. */
export interface Move {
  /** Which parts of the drawing in icon-set.ts. All of them, if there is nothing here. */
  parts?: number[];
  frames: Keyframe[];
  /** In milliseconds. */
  duration: number;
  delay?: number;
}

/** Nothing takes longer than this, together with its delay. */
export const LONGEST = 750;

/** The point of the drawing, of 24 by 24, around which the parts turn or grow. */
const around = (x: number, y: number, frames: Keyframe[]): Keyframe[] =>
  frames.map((frame) => ({ ...frame, transformOrigin: `${x}px ${y}px` }));

/** Goes through these places, and back to its own. */
const go = (...places: [x: number, y: number][]): Keyframe[] =>
  [[0, 0], ...places, [0, 0]].map(([x, y]) => ({ translate: `${x}px ${y}px` }));

const turn = (...degrees: number[]): Keyframe[] => [0, ...degrees].map((angle) => ({ rotate: `${angle}deg` }));

const grow = (...sizes: (number | [x: number, y: number])[]): Keyframe[] =>
  [1, ...sizes, 1].map((size) => ({ scale: [size].flat().join(" ") }));

const fade = (...opacities: number[]): Keyframe[] => opacities.map((opacity) => ({ opacity }));

/** As if somebody drew these parts now, one after the other. Every one has a length of 1, see icons.ts. */
const draw = (parts: number[], duration = 380, pause = 110): Move[] =>
  parts.map((part, index) => ({
    parts: [part],
    frames: [
      { opacity: 0, strokeDasharray: "0 1" },
      { opacity: 1, strokeDasharray: "0.1 1", offset: 0.1 },
      { opacity: 1, strokeDasharray: "1 1" },
    ],
    duration,
    delay: index * pause,
  }));

/** One of the sliders: the line on the left, the knob, and the line on the right. The knob goes to `to`. */
function slide([left, knob, right]: [number, number, number], ends: [number, number, number], to: number): Move[] {
  const [leftEnd, from, rightEnd] = ends;
  const way = to - from;
  const [first, last] = [3, 21];
  const lines = [
    [left, first, (leftEnd + way - first) / (leftEnd - first)],
    [right, last, (last - rightEnd - way) / (last - rightEnd)],
  ] as const;
  return [
    { parts: [knob], frames: go([way, 0]), duration: 700 },
    ...lines.map(([part, end, size]) => ({ parts: [part], frames: around(end, 12, grow([size, 1])), duration: 700 })),
  ];
}

export const MOVES: Record<IconName, Move[]> = {
  // The front falls open, and closes again.
  folder: [
    { parts: [0], frames: [{ opacity: 1 }, { opacity: 0, offset: 0.08 }, { opacity: 0, offset: 0.92 }, { opacity: 1 }], duration: 750 },
    { parts: [1, 2], frames: [{ opacity: 0 }, { opacity: 1, offset: 0.08 }, { opacity: 1, offset: 0.92 }, { opacity: 0 }], duration: 750 },
    {
      parts: [2],
      frames: around(4, 20, [
        { transform: "skewX(15deg) scaleY(1.38)" },
        { transform: "skewX(-4deg) scaleY(0.9)", offset: 0.4 },
        { transform: "skewX(0deg) scaleY(1)", offset: 0.6 },
        { transform: "skewX(15deg) scaleY(1.38)" },
      ]),
      duration: 750,
    },
  ],
  // Arrows take a run-up, and go where they point.
  send: [
    { parts: [0], frames: go([0, 4], [0, -2]), duration: 480 },
    { parts: [1], frames: around(12, 19, grow([1, 0.7], [1, 1.14])), duration: 480 },
  ],
  left: [{ frames: go([-4, 0], [1, 0]), duration: 420 }],
  right: [{ frames: go([4, 0], [-1, 0]), duration: 420 }],
  down: [{ frames: go([0, 4], [0, -1]), duration: 420 }],
  choose: [
    { parts: [0], frames: go([0, 2.5]), duration: 420 },
    { parts: [1], frames: go([0, -2.5]), duration: 420 },
  ],
  fetch: [{ parts: [0, 2], frames: go([0, -3], [0, 2]), duration: 520 }],
  open: [{ parts: [0, 1], frames: go([-2, 2], [2, -2]), duration: 500 }],
  switch: [
    { parts: [0, 1], frames: go([-3, 0], [1, 0]), duration: 500 },
    { parts: [2, 3], frames: go([3, 0], [-1, 0]), duration: 500 },
  ],
  // These look the same after half a turn.
  plus: [{ frames: turn(200, 180), duration: 560 }],
  again: [{ frames: turn(200, 180), duration: 620 }],
  undo: [{ frames: around(12, 13, turn(-38, 8, 0)), duration: 560 }],
  // The wand swings, and the stars twinkle one after the other.
  write: [
    { parts: [0, 1], frames: around(4, 20, turn(-9, 5, 0)), duration: 560 },
    { parts: [2, 5], frames: around(5, 8, grow(0.2)), duration: 420 },
    { parts: [4, 7], frames: around(10, 3, grow(0.2)), duration: 420, delay: 140 },
    { parts: [3, 6], frames: around(19, 16, grow(0.2)), duration: 420, delay: 280 },
  ],
  chat: [{ frames: around(4, 20, grow(0.84, 1.05)), duration: 520 }],
  // The cards move on.
  board: [1, 2, 3].map((part, index) => ({
    parts: [part],
    frames: around(12, 7, grow([1, 0.35], [1, 1.12])),
    duration: 480,
    delay: index * 90,
  })),
  changes: [
    { parts: [1, 2], frames: around(12, 10, grow(0.3, 1.1)), duration: 480 },
    { parts: [3], frames: around(12, 17, grow([0.3, 1], [1.1, 1])), duration: 480, delay: 120 },
  ],
  // The book closes a bit, and opens again.
  skills: [{ parts: [1], frames: around(12, 12, grow([0.72, 1], [1.06, 1])), duration: 520 }],
  start: [{ frames: go([-2.5, 0], [1.5, 0]), duration: 460 }],
  // The first one gets its check mark.
  plan: [...draw([3], 420), { parts: [0, 1, 2], frames: go([1.5, 0]), duration: 420 }],
  // The branch leaves the line.
  branch: [
    ...draw([0], 520),
    { parts: [1, 2], frames: grow(0.9), duration: 520 },
  ],
  // Every slider goes its own way.
  settings: [
    ...slide([0, 2, 6], [10, 14, 14], 9),
    ...slide([8, 7, 4], [8, 8, 12], 14),
    ...slide([1, 3, 5], [12, 16, 16], 9),
  ],
  // The lid is held up on one side.
  trash: [
    { parts: [3, 4], frames: around(20, 6, [{ rotate: "0deg" }, { rotate: "24deg", offset: 0.35 }, { rotate: "20deg", offset: 0.6 }, { rotate: "0deg" }]), duration: 640 },
    { parts: [0, 1], frames: go([0, 1.5]), duration: 640 },
  ],
  // The pen writes on the paper.
  edit: [{ parts: [1], frames: go([-2, 1.5], [1, -1.5], [-1, 1]), duration: 640 }],
  search: [{ frames: go([0, -3], [-3, 0]), duration: 640 }],
  read: [
    { parts: [0], frames: grow([1, 0.12]), duration: 420 },
    { parts: [1], frames: grow(0.3), duration: 420 },
  ],
  // The cursor blinks, after a new line.
  run: [
    { parts: [0], frames: go([1.5, 0]), duration: 360 },
    { parts: [1], frames: fade(1, 0, 1, 0, 1), duration: 700 },
  ],
  test: [
    { frames: around(12, 20, turn(12, -10, 6, 0)), duration: 680 },
    { parts: [1], frames: go([0, -1.5], [0, 1]), duration: 680 },
  ],
  // Turns in its lock.
  key: [{ frames: around(16.5, 7.5, turn(-38, 6, 0)), duration: 600 }],
  power: [{ parts: [0], frames: go([0, 3]), duration: 420 }, ...draw([1], 560)],
  team: [
    { parts: [1, 2], frames: [{ translate: "-6px 0", opacity: 0 }, { translate: "1px 0", opacity: 1 }, { translate: "0 0", opacity: 1 }], duration: 480 },
    { parts: [0, 3], frames: go([0, -1.5]), duration: 380 },
  ],
  person: draw([1, 0], 420, 150),
  // One gets smaller, the other bigger.
  letter: [
    { parts: [0, 1], frames: around(18.5, 16, grow(1.45)), duration: 640 },
    { parts: [2, 3], frames: around(6.5, 16, grow(0.7)), duration: 640 },
  ],
  bell: [
    { frames: around(12, 3, turn(-16, 14, -9, 5, 0)), duration: 700 },
    { parts: [0], frames: go([2.5, 0], [-2.5, 0], [1.5, 0]), duration: 700 },
  ],
  // Somebody types.
  keyboard: [5, 0, 7, 2, 3, 4, 1, 6].map((part, index) => ({
    parts: [part],
    frames: fade(1, 0.1, 1),
    duration: 240,
    delay: index * 55,
  })),
  info: [{ parts: [1, 2], frames: go([0, -2.5], [0, 1]), duration: 480 }],
  // Is pulled apart, and put together.
  plug: [
    { parts: [0, 5], frames: go([1, -1], [-1.8, 1.8]), duration: 620 },
    { parts: [1, 2, 3, 4], frames: go([-1, 1], [1.8, -1.8]), duration: 620 },
  ],
  // The bar comes from below.
  dock: [{ parts: [1], frames: [{ translate: "0 6px", opacity: 0 }, { translate: "0 -1.5px", opacity: 1 }, { translate: "0 0", opacity: 1 }], duration: 520 }],
  // The sun rises behind the hills.
  picture: [
    { parts: [1], frames: [{ translate: "0 7px", opacity: 0 }, { translate: "0 -1px", opacity: 1 }, { translate: "0 0", opacity: 1 }], duration: 560 },
    ...draw([2], 480),
  ],
  file: [{ frames: go([0, -2.5], [0, 0.5]), duration: 420 }],
  attach: draw([0], 560),
  sound: [{ frames: turn(-9, 7, 0), duration: 520 }],
  pause: [{ frames: go([0, -1.5], [0, 0.5]), duration: 420 }],
  loud: draw([1, 2], 300),
  muted: draw([1, 2], 240),
  film: [{ frames: go([-2, 0], [1, 0]), duration: 460 }],
  other: [2, 0, 1].map((part, index) => ({ parts: [part], frames: go([0, -4], [0, 1]), duration: 400, delay: index * 80 })),
  trusted: [{ parts: [0], frames: grow(1.07), duration: 420 }, ...draw([1], 460)],
  asks: [{ parts: [1, 2], frames: turn(-12, 12, -8, 0), duration: 560 }],
  done: draw([0], 420),
  failed: draw([0, 1], 300, 130),
  warning: [
    { frames: around(12, 14, turn(-7, 7, -4, 0)), duration: 520 },
    { parts: [1, 2], frames: fade(1, 0.2, 1), duration: 520 },
  ],
  stop: [{ frames: grow(0.72, 1.08), duration: 420 }],
  minus: [{ frames: grow([0.4, 1]), duration: 380 }],
  stopped: [{ frames: grow([0.4, 1]), duration: 380 }],
  minimize: [{ frames: grow([0.4, 1]), duration: 380 }],
  maximize: [{ frames: grow(0.72, 1.08), duration: 420 }],
  restore: [{ frames: grow(0.72, 1.08), duration: 420 }],
  close: draw([0, 1], 300, 130),
};
