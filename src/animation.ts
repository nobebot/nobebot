import { COLORS, shapeOf, still, WHITE, type Body, type Look, type Size } from "../assets/shapes";
import { Motion, type Act } from "../assets/motion";
import { shutter } from "./blur";
import { isCalm, MOTION } from "./panel/own";

/** Must match `BotState` in src-tauri/src/state.rs. */
export type BotState =
  | "idle"
  | "sleeping"
  | "reading"
  | "writing"
  | "testing"
  | "waiting"
  | "error"
  | "success";

/**
 * How often there may be a new picture while something moves, and while bots only
 * breathe, in milliseconds. What costs is that the window is drawn anew, no matter how
 * little of it changes. So everybody keeps to the same times, and their pictures come
 * together.
 */
const QUICK = 1000 / 30;
const SLOW = 200;
/** How long those at the side wait for the others, see `Manner`. */
const PATIENCE = 1000;

/** How many moments one picture shows at most, if motion is blurred. 255 can be divided by it. */
const MOMENTS = 5;
/** How many of them are new with every picture. */
const NEW = 3;

/** Draws itself, and says when it wants to do that again. */
interface Player {
  /** Comes after the others, and also whenever one of them has changed. */
  readonly isAside?: boolean;
  draw(now: number): number;
}

const due = new Map<Player, number>();
let timer: number | undefined;
let wakes = Infinity;
/** Whether the window is drawn anew in any case, so that more in it costs nothing. */
let isChanged = false;

function plan(): void {
  // Nobody sees it.
  const next = document.hidden ? Infinity : Math.min(...due.values());
  if (next === wakes) return;
  window.clearTimeout(timer);
  wakes = next;
  if (next !== Infinity) timer = window.setTimeout(tick, Math.max(0, next - performance.now()));
}

function tick(): void {
  wakes = Infinity;
  const now = performance.now();
  // Timers may be a bit early.
  const isDue = (at: number) => at <= now + 2;
  isChanged = false;
  for (const [player, at] of due) if (!player.isAside && isDue(at)) due.set(player, player.draw(now));
  for (const [player, at] of due) if (player.isAside && (isChanged || isDue(at))) due.set(player, player.draw(now));
  plan();
}

document.addEventListener("visibilitychange", plan);

/** From now on, until `leave`. */
export function join(player: Player): void {
  due.set(player, 0);
  plan();
}

export function leave(player: Player): void {
  due.delete(player);
  plan();
}

/** The next of the times that everybody keeps to. */
export function soon(time: number, step = QUICK): number {
  return (Math.floor(time / step + 0.01) + 1) * step;
}

const bots = new WeakMap<Element, BotAnimation>();
const seen = new Set<BotAnimation>();
/** Whoever has been scrolled away, or is in something hidden, does not have to move. */
const sight = new IntersectionObserver((entries) => {
  for (const { target, isIntersecting } of entries) bots.get(target)?.see(isIntersecting);
});
const sizes = new ResizeObserver((entries) => {
  for (const { target } of entries) bots.get(target)?.measure();
});

// Another screen may have other pixels.
window.addEventListener("resize", () => seen.forEach((bot) => bot.measure()));
// Whoever rests has no time of its own to go on, see `MOTION`.
window.addEventListener(MOTION, () => seen.forEach((bot) => bot.wake()));
/** Where the moments of a blurred picture are drawn, one after the other. */
const moment = document.createElement("canvas");

/** For those who are not at work, so that nobody has to watch them. */
export interface Manner {
  /** The eyes say nothing. With less motion, they do not move either. */
  canRest?: boolean;
  /** Only blinks at times of its own. Apart from that, it moves when others do. */
  isAside?: boolean;
}

/** A bot that lives on a canvas. */
export class BotAnimation implements Player {
  readonly #canvas: HTMLCanvasElement;
  readonly #context: CanvasRenderingContext2D;
  readonly #size: Size;
  readonly #motion: Motion;
  readonly #canRest: boolean;
  readonly isAside: boolean;
  #look: Look;
  #act: Act | undefined;
  /** How many pixels of the screen one of the artwork has. */
  #zoom = 1;
  /** What is on the canvas now. */
  #drawn = "";
  /** What the bot has just looked like, for motion blur. The last one is now. */
  #trail: { at: number; parts: Parts }[] = [];
  #isSeen = false;

  constructor(canvas: HTMLCanvasElement, look: Look, size: Size, { canRest = false, isAside = false }: Manner = {}) {
    const context = canvas.getContext("2d");
    if (!context) throw new Error("Canvas 2D is not available");
    canvas.width = size.frame;
    canvas.height = size.frame;
    this.#canvas = canvas;
    this.#context = context;
    this.#look = look;
    this.#size = size;
    this.#motion = new Motion(size, performance.now(), isCalm);
    this.#canRest = canRest;
    this.isAside = isAside;
    bots.set(canvas, this);
    sight.observe(canvas);
    sizes.observe(canvas);
  }

  /** The canvas is not needed any more. */
  stop(): void {
    leave(this);
    sight.unobserve(this.#canvas);
    sizes.unobserve(this.#canvas);
    seen.delete(this);
  }

  /** Goes on if the bot already does that. */
  play(act: Act): void {
    if (act === this.#act) return;
    this.#motion.play(act, performance.now(), this.#act === undefined);
    const isFirst = this.#act === undefined;
    this.#act = act;
    if (isFirst) this.draw(performance.now());
    if (this.#isSeen) join(this);
  }

  /** The same bot looks different now, and goes on with what it does. */
  wear(look: Look): void {
    this.#look = look;
    this.#trail = [];
    this.#drawn = "";
    this.draw(performance.now());
  }

  see(isSeen: boolean): void {
    this.#isSeen = isSeen;
    if (!isSeen) {
      seen.delete(this);
      return leave(this);
    }
    seen.add(this);
    this.measure();
    this.wake();
  }

  /** Has a look at once at what there is to do. */
  wake(): void {
    if (this.#act) join(this);
  }

  /** The style sheet and the screen decide how big it is. */
  measure(): void {
    const zoom = Math.round((this.#canvas.offsetWidth * window.devicePixelRatio) / this.#size.frame);
    if (zoom === 0 || zoom === this.#zoom) return;
    this.#zoom = zoom;
    this.#canvas.width = this.#canvas.height = zoom * this.#size.frame;
    this.#drawn = "";
    this.#trail = [];
    this.draw(performance.now());
  }

  draw(now: number): number {
    const isResting = this.#canRest && isCalm();
    const moments = isResting ? [this.#parts(still(this.#size))] : this.#moments(now);
    const { at, isQuick } = isResting ? { at: Infinity, isQuick: false } : this.#motion.next(now, this.isAside);
    // Sharp as soon as it stands still.
    const shown = isQuick ? moments : moments.slice(-1);
    const pictures = shown.map(({ body, eyes }) => `${body.join()};${eyes.join()}`);
    const isSharp = pictures.every((picture) => picture === pictures[0]);
    const picture = isSharp ? pictures[0]! : pictures.join("|");
    if (picture !== this.#drawn) {
      this.#drawn = picture;
      isChanged = true;
      const { width, height } = this.#canvas;
      this.#context.clearRect(0, 0, width, height);
      if (isSharp) paint(this.#context, this.#look, shown[0]!.body, shown[0]!.eyes);
      else this.#blend(shown);
    }
    if (isQuick) return soon(now);
    const next = soon(Math.max(at, now) - 1);
    if (this.isAside) return isResting ? next : Math.min(next, soon(now, PATIENCE));
    return this.#motion.isBreathing ? Math.min(next, soon(now, SLOW)) : next;
  }

  #parts(body: Body): Parts {
    return shapeOf(this.#look.shape, body, this.#size, this.#zoom);
  }

  /** What the picture shows: only this moment, or also those just before it. */
  #moments(now: number): Parts[] {
    const partsAt = (at: number) => this.#parts(this.#motion.at(at));
    const time = shutter();
    const last = this.#trail.at(-1)?.at ?? now;
    if (time === 0 || now - last > 3 * QUICK || now <= last) {
      const parts = partsAt(now);
      this.#trail = time === 0 ? [] : [{ at: now, parts }];
      return [parts];
    }
    for (let step = 1; step <= NEW; step += 1) {
      const at = last + ((now - last) * step) / NEW;
      this.#trail.push({ at, parts: partsAt(at) });
    }
    this.#trail = this.#trail.filter(({ at }) => at >= now - time);
    const end = this.#trail.length - 1;
    // Evenly from all of them. Some may come twice.
    return Array.from({ length: MOMENTS }, (_, index) => this.#trail[Math.round((index * end) / (MOMENTS - 1))]!.parts);
  }

  /** All of them on top of each other, each with the same share. */
  #blend(all: Parts[]): void {
    const { width, height } = this.#canvas;
    const context = moment.getContext("2d");
    if (!context) return;
    if (moment.width !== width || moment.height !== height) Object.assign(moment, { width, height });
    this.#context.save();
    this.#context.globalAlpha = 1 / all.length;
    this.#context.globalCompositeOperation = "lighter";
    for (const { body, eyes } of all) {
      context.clearRect(0, 0, width, height);
      paint(context, this.#look, body, eyes);
      this.#context.drawImage(moment, 0, 0);
    }
    this.#context.restore();
  }
}

type Parts = ReturnType<typeof shapeOf>;

export function paint(context: CanvasRenderingContext2D, look: Look, body: Parts["body"], eyes: Parts["eyes"]): void {
  context.fillStyle = COLORS[look.color];
  for (const rect of body) context.fillRect(...rect);
  context.fillStyle = WHITE;
  for (const rect of eyes) context.fillRect(...rect);
}
