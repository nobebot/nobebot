/**
 * How the bots move.
 *
 * Artwork, covered by assets/LICENSE.md, not by LICENSE.
 *
 * Every state is an endless row of moves from one pose to the next. How long they take,
 * and where the bots look, is left to chance, so that no two of them ever do the same at
 * the same time. Breathing and blinking come on top of it.
 */
import type { BotState } from "../src/animation";
import type { Body, Eyes, Rect, Size } from "./shapes";

/** What somebody does. The last two are for those who have calmed down after their work. */
export type Act = BotState | "glad" | "upset";

/** In pixels of the large artwork. Whatever is missing is as in the pose of rest. */
interface Pose {
  eyes?: Eyes;
  look?: readonly [x: number, y: number];
  dx?: number;
  dy?: number;
  squash?: number;
}

type Ease = (part: number) => number;
/** Slow at the start and at the end. */
const soft: Ease = (part) => part * part * (3 - 2 * part);
const steady: Ease = (part) => part;
/** As something that is thrown up, and that falls down. */
const rise: Ease = (part) => part * (2 - part);
const fall: Ease = (part) => part * part;

/** Takes `time` to get into the pose, and then stays in it. In milliseconds. */
interface Move {
  pose: Pose;
  time: number;
  stay: number;
  ease: Ease;
}

const move = (pose: Pose, time: number, stay = 0, ease = soft): Move => ({ pose, time, stay, ease });

/** Everything that is left to chance. */
class Luck {
  #random: () => number;

  constructor(random: () => number) {
    this.#random = random;
  }

  between(least: number, most: number): number {
    return least + (most - least) * this.#random();
  }

  /** Whether something happens that does so in this part of all cases. */
  is(part: number): boolean {
    return this.#random() < part;
  }

  /** One way or the other. */
  side(): number {
    return this.is(0.5) ? 1 : -1;
  }
}

type Script = (luck: Luck) => Generator<Move, never>;

/** Looks around, and at the user in between. */
function* idle(luck: Luck): Generator<Move, never> {
  for (;;) {
    yield move({}, luck.between(200, 320), luck.between(900, 3200));
    const [x, y] = [luck.side() * luck.between(2, 3), luck.between(-1, 1)];
    yield move({ look: [x, y] }, luck.between(160, 280), luck.between(500, 1600));
    if (luck.is(0.35)) yield move({ look: [-x, y] }, luck.between(260, 400), luck.between(400, 1200));
  }
}

function* sleeping(luck: Luck): Generator<Move, never> {
  for (;;) yield move({ eyes: "shut", look: [0, 2], squash: 1 }, 700, luck.between(20_000, 60_000));
}

/** The eyes follow the lines, some words at a time. */
function* reading(luck: Luck): Generator<Move, never> {
  for (;;) {
    for (const y of [-1, 1, 3]) {
      let x = -3;
      yield move({ eyes: "small", look: [x, y] }, luck.between(160, 220), luck.between(120, 260));
      while (x < 3) {
        x = Math.min(3, x + luck.between(1.2, 2.6));
        yield move({ eyes: "small", look: [x, y] }, luck.between(90, 140), luck.between(80, 240));
      }
    }
    if (luck.is(0.4)) yield move({ eyes: "small", look: [0, -2] }, 240, luck.between(500, 1100));
  }
}

/** Looks down and types, now and then with a pause to think. */
function* writing(luck: Luck): Generator<Move, never> {
  for (;;) {
    for (let taps = Math.round(luck.between(6, 14)); taps > 0; taps -= 1) {
      const x = luck.side() * luck.between(1, 2);
      yield move({ eyes: "low", look: [x, 1], squash: 1.5 }, luck.between(80, 110), 0);
      yield move({ eyes: "low", look: [x, 1] }, luck.between(90, 130), luck.is(0.25) ? luck.between(60, 160) : 0);
    }
    yield move({ eyes: "low", look: [0, 1] }, 200, luck.between(200, 700));
    if (luck.is(0.3)) yield move({ look: [luck.side() * 2, -1] }, 220, luck.between(400, 900));
  }
}

/** The eyes go round while the body sways. */
function* testing(luck: Luck): Generator<Move, never> {
  const parts = 12;
  for (let part = 0; ; part += 1) {
    const angle = (2 * Math.PI * part) / parts;
    const [x, y] = [Math.sin(angle), -Math.cos(angle)];
    yield move({ eyes: "small", look: [3 * x, 3 * y], dx: 2 * x }, luck.between(90, 130), 0, steady);
  }
}

/** Crouches, jumps and lands. */
function* jump(eyes: Eyes, height: number, time: number): Generator<Move, void> {
  yield move({ eyes, squash: 2.5 }, 130, 30);
  yield move({ eyes, dy: -height }, time, 0, rise);
  yield move({ eyes }, time, 0, fall);
  yield move({ eyes, squash: 2 }, 70, 0, rise);
  yield move({ eyes }, 160);
}

/** Hops twice to be noticed, because the user has to decide something. */
function* waiting(luck: Luck): Generator<Move, never> {
  for (;;) {
    yield* jump("wide", 5, luck.between(130, 150));
    yield* jump("wide", luck.between(3.5, 5), luck.between(120, 140));
    yield move({ eyes: "wide" }, 100, luck.between(1000, 2000));
  }
}

/** Shakes, then sinks down. */
function* error(luck: Luck): Generator<Move, never> {
  for (;;) {
    for (const dx of [-2, 2, -2, 2, -1.5, 1.5, -1, 1]) yield move({ eyes: "crossed", dx }, 70);
    yield move({ eyes: "crossed", squash: 2.5 }, 420, luck.between(900, 1800));
    yield move({ eyes: "crossed", squash: 1 }, 700, luck.between(900, 1800));
  }
}

/** A big jump, then a little dance. */
function* success(luck: Luck): Generator<Move, never> {
  for (;;) {
    yield* jump("happy", 7, luck.between(170, 200));
    const side = luck.side();
    for (let step = 0; step < 6; step += 1) {
      const dx = side * (step % 2 ? 2 : -2);
      yield move({ eyes: "happy", dx, squash: step % 2 }, luck.between(220, 280), 40);
    }
    yield move({ eyes: "happy" }, 240, luck.between(500, 1500));
  }
}

function resting(eyes: Eyes, squash: number): Script {
  return function* () {
    for (;;) yield move({ eyes, squash }, 400, 60_000);
  };
}

const SCRIPTS: Record<Act, Script> = {
  idle,
  sleeping,
  reading,
  writing,
  testing,
  waiting,
  error,
  success,
  glad: resting("happy", 0),
  upset: resting("crossed", 1),
};

/** How many rows a breath takes, and how long, in milliseconds. */
const BREATHS: Record<Act, { depth: number; time: readonly [least: number, most: number] }> = {
  sleeping: { depth: 2.4, time: [4400, 6200] },
  idle: { depth: 1.6, time: [3400, 4800] },
  glad: { depth: 1.6, time: [3400, 4800] },
  upset: { depth: 1.6, time: [4400, 6200] },
  // They have something else to do, and it would only make their moves uneven.
  waiting: { depth: 0, time: [3400, 4800] },
  reading: { depth: 1.2, time: [3000, 4200] },
  writing: { depth: 0, time: [3000, 4200] },
  testing: { depth: 0, time: [3000, 4200] },
  error: { depth: 0, time: [3000, 4200] },
  success: { depth: 0, time: [3000, 4200] },
};

/** How long the eyes take to shut, stay shut and open again. */
const BLINK = [70, 30, 90] as const;
const BLINK_TIME = BLINK[0] + BLINK[1] + BLINK[2];

/** When the next picture is needed, in milliseconds. */
export interface Next {
  at: number;
  /** Something moves right now. Otherwise, the bot only breathes, or waits. */
  isQuick: boolean;
}

/** The motion of one bot. All times come from outside, in milliseconds. */
export class Motion {
  #size: Size;
  #luck: Luck;
  #act: Act = "idle";
  #script: Generator<Move, never>;
  /** Where the current move began, and what it leads to. */
  #from: Body;
  #to: Body;
  #move: Move;
  #start = 0;
  /** Since when it does what it does. */
  #since = -Infinity;
  #breath = { start: 0, time: 4000, before: 0 };
  #blink = 0;
  /** Whether only the eyes may move, for those who want less motion. */
  #isStill: () => boolean;

  constructor(size: Size, now: number, isStill: () => boolean = () => false, random = Math.random) {
    this.#size = size;
    this.#luck = new Luck(random);
    this.#isStill = isStill;
    this.#script = SCRIPTS.idle(this.#luck);
    this.#move = move({}, 0);
    this.#from = this.#to = this.#body({});
    this.#start = now;
    // Somewhere in the middle of a breath, or all of them would begin together.
    const time = this.#luck.between(...BREATHS.idle.time);
    this.#breath = { start: now - this.#luck.between(0, time), time, before: 0 };
    this.#blink = now + this.#luck.between(300, 5000);
  }

  /** Goes over into it from wherever the bot is. `isAtOnce` is for the first picture. */
  play(act: Act, now: number, isAtOnce = false): void {
    const last = this.#place(now);
    this.#breath.before = this.#depth(now);
    this.#act = act;
    this.#since = now;
    this.#script = SCRIPTS[act](this.#luck);
    this.#begin(now, last);
    if (!isAtOnce) return;
    this.#from = this.#to;
    this.#breath.before = BREATHS[act].depth;
  }

  /** How the bot looks at this time, which must not be earlier than the last one. */
  at(now: number): Body {
    while (now >= this.#end) {
      const end = this.#end;
      // The computer may have slept, and then there is nothing to catch up with.
      this.#begin(now - end > 1000 ? now : end, this.#to);
    }
    const body = this.#place(now);
    const breath = this.#breath;
    while (now >= breath.start + breath.time) {
      const end = breath.start + breath.time;
      breath.start = now - end > 1000 ? now : end;
      breath.time = this.#luck.between(...BREATHS[this.#act].time);
    }
    if (now >= this.#blink + BLINK_TIME) {
      const pause = this.#luck.is(0.15) ? 120 : this.#luck.between(2200, 6500);
      this.#blink = now + pause;
    }
    if (this.#isStill()) return { ...body, dx: 0, dy: 0, squash: 0, eyes: this.#lid(body.eyes, now) };
    const wave = (1 - Math.cos((2 * Math.PI * (now - breath.start)) / breath.time)) / 2;
    const squash = body.squash + wave * this.#depth(now) * this.#size.reach;
    return { ...body, squash, eyes: this.#lid(body.eyes, now) };
  }

  /** `onlyLids` is for those whose other moves may come a bit later. */
  next(now: number, onlyLids = false): Next {
    const isMoving = !onlyLids && now < this.#start + this.#move.time;
    const isBlinking = this.#blinks && now >= this.#blink;
    if (isMoving || isBlinking) return { at: now, isQuick: true };
    return { at: Math.min(onlyLids ? Infinity : this.#end, this.#blinks ? this.#blink : Infinity), isQuick: false };
  }

  /** Whether the body goes up and down on its own at the moment. */
  get isBreathing(): boolean {
    return BREATHS[this.#act].depth > 0 && !this.#isStill();
  }

  get #end(): number {
    return this.#start + this.#move.time + this.#move.stay;
  }

  /** Eyes that are more than a line or a box do not blink. */
  get #blinks(): boolean {
    return this.#to.eyes.length === 1 && this.#to.eyes !== this.#size.eyes.shut;
  }

  #begin(start: number, from: Body): void {
    this.#move = this.#script.next().value;
    this.#start = start;
    this.#from = from;
    this.#to = this.#body(this.#move.pose);
  }

  #body({ eyes = "open", look = [0, 0], dx = 0, dy = 0, squash = 0 }: Pose): Body {
    const { reach, glance } = this.#size;
    return {
      eyes: this.#size.eyes[eyes],
      look: [look[0] * glance, look[1] * glance],
      dx: dx * reach,
      dy: dy * reach,
      squash: squash * reach,
    };
  }

  /** On the way from one pose to the next. */
  #place(now: number): Body {
    const { time, ease } = this.#move;
    const part = time === 0 ? 1 : Math.max(0, Math.min(1, (now - this.#start) / time));
    if (part === 1) return this.#to;
    const [from, to] = [this.#from, this.#to];
    const by = ease(part);
    return {
      eyes: this.#change(from.eyes, to.eyes, by),
      look: [mix(from.look[0], to.look[0], by), mix(from.look[1], to.look[1], by)],
      dx: mix(from.dx, to.dx, by),
      dy: mix(from.dy, to.dy, by),
      squash: mix(from.squash, to.squash, by),
    };
  }

  /** From the breath of the last act to that of this one. */
  #depth(now: number): number {
    const part = Math.max(0, Math.min(1, (now - this.#since) / 600));
    return mix(this.#breath.before, BREATHS[this.#act].depth, soft(part));
  }

  /** Eyes that cannot turn into others shut in between. */
  #change(from: readonly Rect[], to: readonly Rect[], part: number): readonly Rect[] {
    if (from === to) return to;
    const [a, b] = [from[0]!, to[0]!];
    if (from.length === 1 && to.length === 1) return [mixed(a, b, part)];
    const [shut] = this.#size.eyes.shut as [Rect];
    if (part < 0.5) return from.length === 1 ? [mixed(a, shut, 2 * part)] : from;
    return to.length === 1 ? [mixed(shut, b, 2 * part - 1)] : to;
  }

  #lid(eyes: readonly Rect[], now: number): readonly Rect[] {
    const time = now - this.#blink;
    if (time < 0 || time >= BLINK_TIME || !this.#blinks || eyes.length !== 1) return eyes;
    const [shutting, shut, opening] = BLINK;
    const part = time < shutting ? time / shutting : Math.min(1, (BLINK_TIME - time) / opening);
    return time >= shutting && time < shutting + shut
      ? this.#size.eyes.shut
      : [mixed(eyes[0]!, this.#size.eyes.shut[0]!, part)];
  }
}

function mix(from: number, to: number, part: number): number {
  return from + (to - from) * part;
}

function mixed(from: Rect, to: Rect, part: number): Rect {
  return from.map((value, index) => mix(value, to[index]!, part)) as Rect;
}
