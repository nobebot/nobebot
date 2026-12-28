import { COLORS, LARGE, shapeOf, SMALL, still, type Look, type Size } from "../assets/shapes";
import type { Act } from "../assets/motion";
import { BotAnimation, paint, type Manner } from "./animation";
import { el } from "./panel/dom";

/** A small still picture, in the middle of its square. */
export function avatar(look: Look): HTMLCanvasElement {
  return picture(look, SMALL);
}

/** Where a still picture has the first row below the shape. */
function groundOf({ shape }: Look, size: Size): number {
  // In a row of large ones, all of them stand on the same line.
  if (size === LARGE) return LARGE.still - 1;
  const height = SMALL.shapes[shape].rows.length;
  return Math.floor((SMALL.still - height) / 2) + height;
}

/** Takes the place of a still picture, and moves. */
export class LiveAvatar {
  /** Larger than the still one, so that there is room to jump. The style sheet lets it stick out. */
  readonly element = el("canvas", "avatar live");
  #look: Look = { shape: "circle", color: "violet" };
  readonly #size: Size;
  readonly #animation: BotAnimation;

  constructor(size = SMALL, manner?: Manner) {
    this.#size = size;
    this.#animation = new BotAnimation(this.element, this.#look, size, manner);
    this.element.setAttribute("aria-hidden", "true");
  }

  show(look: Look, act: Act): void {
    if (!isSameLook(this.#look, look)) this.#animation.wear(look);
    this.#look = look;
    this.element.style.setProperty("--above", String(this.#size.ground - groundOf(look, this.#size)));
    this.#animation.play(act);
  }
}

/** A larger still picture, for a row of bots that stand next to each other. */
export function portrait(look: Look): HTMLCanvasElement {
  return picture(look, LARGE);
}

function picture(look: Look, size: Size): HTMLCanvasElement {
  const canvas = el("canvas", "avatar");
  canvas.setAttribute("aria-hidden", "true");
  canvas.width = size.still;
  canvas.height = size.still;
  const context = canvas.getContext("2d");
  if (!context) throw new Error("Canvas 2D is not available");
  context.translate((size.still - size.frame) / 2, groundOf(look, size) - size.ground);
  const { body, eyes } = shapeOf(look.shape, still(size), size);
  paint(context, look, body, eyes);
  return canvas;
}

/** Lets the style sheet show every pixel of a bot as whole pixels of the screen. */
export function followScreen(): void {
  const update = () => {
    document.documentElement.style.setProperty("--dpr", String(window.devicePixelRatio));
  };
  update();
  // Also when the window moves to a screen with another scale.
  window.addEventListener("resize", update);
}

export function isSameLook(a: Look | undefined, b: Look): boolean {
  return a?.shape === b.shape && a.color === b.color;
}

/** Lets the style sheet use the color of a bot as `--bot`. */
export function setColor(element: HTMLElement, { color }: Pick<Look, "color">): void {
  element.style.setProperty("--bot", COLORS[color]);
}
