import { SMALL, type Look } from "../../assets/shapes";
import type { Act } from "../../assets/motion";
import { BotAnimation, join, leave, soon, type BotState } from "../animation";
import { isSameLook } from "../figure";
import { el } from "../panel/dom";
import { isCalm } from "../panel/own";
import type { Bot, Mood } from "./view";

/** How long somebody is glad or upset. After that, only the eyes say so. */
const EXCITED = 6000;
/** How much of the ring goes round while nobody knows how far a bot is, in percent. */
const WANDERING = 30;
/** How long that takes, in milliseconds. */
const ROUND = 2000;
const SVG = "http://www.w3.org/2000/svg";

/** What a bot shows with its body. */
interface Shown {
  look: Look;
  mood: Mood;
  /** More exact than the mood, while it works. */
  state: BotState;
}

/** A bot in its ring. The style sheet gives the ring its color. */
export class Face {
  readonly element = el("span", "face");
  #ring = document.createElementNS(SVG, "svg");
  /** The part that shines while the bot works. The whole ring is below it. */
  #arc = circle("arc");
  #bot = el("canvas", "bot");
  #animation: BotAnimation | undefined;
  #shown: Shown | undefined;
  #isRested = false;
  #calming: number | undefined;
  #isTurning = false;
  /** Not every ring is at the same place. */
  #ahead = Math.random();

  constructor() {
    this.#ring.setAttribute("class", "ring");
    this.#ring.setAttribute("viewBox", "0 0 52 52");
    this.#ring.append(circle("track"), this.#arc);
    this.element.setAttribute("aria-hidden", "true");
    this.element.append(this.#ring, this.#bot);
  }

  show(look: Look, mood: Mood, state: BotState, progress: Bot["progress"] = null): void {
    const last = this.#shown;
    this.#shown = { look, mood, state };
    if (mood !== last?.mood) {
      this.element.dataset.mood = mood;
      this.#isRested = false;
      window.clearTimeout(this.#calming);
      if (mood === "done" || mood === "failed") {
        this.#calming = window.setTimeout(() => {
          this.#isRested = true;
          this.#play();
        }, EXCITED);
      }
    }
    this.#animation ??= new BotAnimation(this.#bot, look, SMALL);
    if (last && !isSameLook(last.look, look)) this.#animation.wear(look);
    this.#play();
    // Only a list of the bot says how far it is. Otherwise, a part of the ring goes round.
    const part = progress ? (100 * progress.done) / progress.total : WANDERING;
    this.#ring.classList.toggle("counted", progress !== null);
    // Lines have round ends, so nothing would still be a dot.
    this.#arc.toggleAttribute("hidden", part === 0);
    this.#arc.setAttribute("stroke-dasharray", `${part} 100`);
    this.#turn(mood === "working" && progress === null);
  }

  /** Nobody sees it any more. */
  stop(): void {
    this.#animation?.stop();
    this.#turn(false);
    window.clearTimeout(this.#calming);
  }

  /** At the same times as the bots move, because every picture has its price. */
  draw(now: number): number {
    const part = isCalm() ? 0 : (now / ROUND + this.#ahead) % 1;
    this.#arc.setAttribute("transform", `rotate(${Math.round(360 * part)} 26 26)`);
    return isCalm() ? now + ROUND : soon(now);
  }

  #turn(isOn: boolean): void {
    if (isOn === this.#isTurning) return;
    this.#isTurning = isOn;
    if (isOn) return join(this);
    leave(this);
    this.#arc.removeAttribute("transform");
  }

  #play(): void {
    const { mood, state } = this.#shown!;
    this.#animation?.play(this.#isRested ? (mood === "done" ? "glad" : "upset") : stateOf(mood, state));
  }
}

function circle(name: string): SVGCircleElement {
  const element = document.createElementNS(SVG, "circle");
  element.setAttribute("class", name);
  element.setAttribute("cx", "26");
  element.setAttribute("cy", "26");
  element.setAttribute("r", "24.5");
  // So that parts of it are in percent.
  element.setAttribute("pathLength", "100");
  return element;
}

/** What the body does. While it works, its eyes always look around. */
function stateOf(mood: Mood, state: BotState): Act {
  switch (mood) {
    case "free":
      return "sleeping";
    case "done":
      return "success";
    case "failed":
      return "error";
    case "waiting":
      return "waiting";
    case "working":
      return state === "sleeping" || state === "waiting" ? "idle" : state;
  }
}

/** For bots of which only the state is known. */
export function moodOf(state: BotState): Mood {
  const moods: Partial<Record<BotState, Mood>> = {
    idle: "free",
    sleeping: "free",
    waiting: "waiting",
    success: "done",
    error: "failed",
  };
  return moods[state] ?? "working";
}
