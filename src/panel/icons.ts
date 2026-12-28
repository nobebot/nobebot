import { MOVES } from "./icon-moves";
import { ICONS, type IconName } from "./icon-set";
import { LOGOS, type Logo } from "./logos";
import { isCalm } from "./own";

export type { IconName };

const SVG = "http://www.w3.org/2000/svg";

/** How big it is, and how thick its lines are, is in palette.css. */
export function icon(name: IconName): SVGSVGElement {
  const svg = picture();
  svg.setAttribute("fill", "none");
  svg.setAttribute("stroke", "currentColor");
  svg.setAttribute("stroke-linecap", "round");
  svg.setAttribute("stroke-linejoin", "round");
  svg.dataset.icon = name;
  for (const [tag, attributes] of ICONS[name]) {
    const part = document.createElementNS(SVG, tag);
    for (const [key, value] of Object.entries(attributes)) part.setAttribute(key, String(value));
    // For those that are drawn, see icon-moves.ts.
    part.setAttribute("pathLength", "1");
    svg.append(part);
  }
  return svg;
}

/** The mark of whoever makes a model or an engine. */
export function logo(name: Logo): SVGSVGElement {
  const svg = picture();
  svg.setAttribute("width", "16");
  svg.setAttribute("height", "16");
  svg.setAttribute("fill", "currentColor");
  svg.setAttribute("fill-rule", "evenodd");
  const path = document.createElementNS(SVG, "path");
  path.setAttribute("d", LOGOS[name]);
  svg.append(path);
  return svg;
}

function picture(): SVGSVGElement {
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  return svg;
}

/** What plays the icons in it, wherever the mouse is on it. */
const CONTROLS = "button, summary, [role=option]";
const playing = new WeakSet<SVGSVGElement>();

/** Lets icons move once when the mouse or the keyboard gets to them. */
export function animateIcons(): void {
  document.addEventListener("pointerover", ({ target, relatedTarget, pointerType }) => {
    if (pointerType !== "touch") reach(target, relatedTarget);
  });
  document.addEventListener("focusin", ({ target }) => {
    // Only for those who move with the keyboard, see keyboard.ts.
    if (document.documentElement.classList.contains("keys")) reach(target, null);
  });
}

function reach(target: EventTarget | null, from: EventTarget | null): void {
  if (!(target instanceof Element) || isCalm()) return;
  const place = target.closest(CONTROLS);
  if (!place || place.matches(":disabled")) return;
  // It was there before, only on another part of it.
  if (from instanceof Node && place.contains(from)) return;
  for (const svg of place.querySelectorAll<SVGSVGElement>("svg[data-icon]")) play(svg);
}

function play(svg: SVGSVGElement): void {
  if (playing.has(svg)) return;
  playing.add(svg);
  const animations = MOVES[svg.dataset.icon as IconName].flatMap(({ parts, frames, duration, delay = 0 }) => {
    const moving = parts ? parts.map((part) => svg.children[part]!) : [...svg.children];
    // What comes later already waits in its first place.
    return moving.map((part) => part.animate(frames, { duration, delay, fill: "backwards", easing: "ease-in-out" }));
  });
  void Promise.allSettled(animations.map(({ finished }) => finished)).then(() => playing.delete(svg));
}
