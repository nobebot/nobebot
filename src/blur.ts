import { isCalm, settings } from "./panel/own";

/**
 * Motion blur, if the user wants it. Everything is sharp as soon as it stands still, and
 * nothing that somebody may be reading gets blurred.
 */

/** How long what a bot does can be seen in a single picture, at full strength, in milliseconds. */
const SHUTTER = 130;
/** How far something slides in, in pixels, and how long that takes, in milliseconds. */
const WAY = 18;
const SLIDE = 170;
/** How strong the blur is at first when something slides in, at full strength. */
const START = 9;
/** For what follows the mouse: how much of its last step gets blurred, and how much at most. */
const TRAIL = 0.5;
const MOST = 14;
/** After such a time without a step, in milliseconds, it stands still. */
const STANDS = 50;

/** From 0, which is off, to 1. */
function strength(): number {
  return settings.motion_blur && !isCalm() ? settings.blur_strength / 100 : 0;
}

export function shutter(): number {
  return SHUTTER * strength();
}

const SVG = "http://www.w3.org/2000/svg";
/** Everything that moves at the same time needs its own. Blurs only along the way. */
const filters = new WeakMap<HTMLElement, SVGElement>();
let count = 0;
/** What moves at the moment, and how to end that. */
const moving = new WeakMap<HTMLElement, () => void>();

function blur(element: HTMLElement, x: number, y: number): void {
  let effect = filters.get(element);
  if (!effect) {
    const svg = document.createElementNS(SVG, "svg");
    svg.setAttribute("width", "0");
    svg.setAttribute("height", "0");
    svg.setAttribute("aria-hidden", "true");
    svg.style.position = "absolute";
    const filter = document.createElementNS(SVG, "filter");
    count += 1;
    filter.id = `blur-${count}`;
    // With room for what goes over the edge.
    for (const [name, value] of [["x", "-20%"], ["y", "-40%"], ["width", "140%"], ["height", "180%"]] as const) {
      filter.setAttribute(name, value);
    }
    filter.setAttribute("color-interpolation-filters", "sRGB");
    effect = document.createElementNS(SVG, "feGaussianBlur");
    filter.append(effect);
    svg.append(filter);
    document.body.append(svg);
    filters.set(element, effect);
  }
  effect.setAttribute("stdDeviation", `${x.toFixed(1)} ${y.toFixed(1)}`);
  if (x < 0.3 && y < 0.3) return sharpen(element);
  element.style.filter = `url(#${effect.parentElement!.id})`;
  blurred.add(element);
  sweep();
}

function sharpen(element: HTMLElement): void {
  element.style.filter = "";
  blurred.delete(element);
}

/**
 * WebKitGTK only draws those parts of a window anew that have changed. When something
 * with a filter moves, it forgets a part of where that was, and the blurred picture stays
 * there, in the see-through window of the dock even for good. So as long as anything is
 * blurred, and for a few pictures more, the whole window changes a bit in every picture.
 */
const blurred = new Set<HTMLElement>();
/** How many pictures more. */
const AFTER = 3;
const isForgetful = navigator.userAgent.includes("Linux");
let cover: HTMLElement | undefined;

function sweep(): void {
  if (!isForgetful || cover) return;
  const sheet = document.createElement("div");
  cover = sheet;
  sheet.setAttribute("aria-hidden", "true");
  sheet.style.cssText = "position: fixed; inset: 0; z-index: 99; pointer-events: none";
  document.body.append(sheet);
  let left = AFTER;
  let isOdd = false;
  const next = () => {
    left = blurred.size > 0 ? AFTER : left - 1;
    if (left < 0) {
      sheet.remove();
      cover = undefined;
      return;
    }
    isOdd = !isOdd;
    // The faintest that there is, so nobody can see it.
    sheet.style.background = isOdd ? "rgb(0 0 0 / 0.4%)" : "";
    requestAnimationFrame(next);
  };
  next();
}

/** Lets something that has just appeared come from there. Without motion blur, it is simply there. */
export function slideIn(element: HTMLElement, from: "left" | "right" | "up" | "down", onEnd = () => {}): void {
  moving.get(element)?.();
  const power = strength();
  if (power === 0) return;
  const isUpright = from === "up" || from === "down";
  const way = from === "left" || from === "up" ? -WAY : WAY;
  const start = performance.now();
  let frame = 0;
  const end = () => {
    cancelAnimationFrame(frame);
    moving.delete(element);
    element.style.translate = "";
    sharpen(element);
    onEnd();
  };
  const show = () => {
    const left = 1 - (performance.now() - start) / SLIDE;
    if (left <= 0 || !element.isConnected) return end();
    const offset = way * left ** 3;
    // As fast as it goes at this moment.
    const speed = START * power * left ** 2;
    element.style.translate = isUpright ? `0 ${offset}px` : `${offset}px 0`;
    blur(element, isUpright ? 0 : speed, isUpright ? speed : 0);
    frame = requestAnimationFrame(show);
  };
  moving.set(element, end);
  show();
}

const standing = new WeakMap<HTMLElement, number>();

/** Something that the user drags has gone this far with its last step. */
export function follow(element: HTMLElement, x: number, y: number): void {
  const power = strength();
  if (power === 0) return;
  const part = (way: number) => Math.min(MOST, Math.abs(way) * TRAIL) * power;
  blur(element, part(x), part(y));
  window.clearTimeout(standing.get(element));
  standing.set(element, window.setTimeout(() => sharpen(element), STANDS));
}

/**
 * The strip on the left gets wider, but nothing in it moves, and what is beside it may be
 * read. So only its edge is soft while it is on its way.
 */
export function softenEdge(element: HTMLElement): void {
  element.addEventListener("transitionrun", ({ target, propertyName }) => {
    if (target !== element || propertyName !== "width") return;
    element.style.setProperty("--soft-edge", `${Math.round(56 * strength())}px`);
    element.classList.toggle("sliding", strength() > 0);
  });
  for (const type of ["transitionend", "transitioncancel"] as const) {
    element.addEventListener(type, ({ target, propertyName }) => {
      if (target === element && propertyName === "width") element.classList.remove("sliding");
    });
  }
}
