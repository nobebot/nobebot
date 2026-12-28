import type { BotState } from "../animation";
import { button, el } from "../panel/dom";
import { step } from "../panel/popup";
import { text } from "../panel/text";
import { Face } from "./face";
import { currentStep, nameOf } from "./names";
import type { Bot, Update } from "./view";

interface Row {
  element: HTMLButtonElement;
  face: Face;
  name: HTMLElement;
  line: HTMLElement;
  status: HTMLElement;
}

/** Everybody in the profile, by team. */
export class List {
  readonly element = el("div", "list");
  #rows = new Map<number, Row>();
  #drawn = "";
  #choose: (bot: number) => void;

  constructor(choose: (bot: number) => void) {
    this.#choose = choose;
    this.element.setAttribute("role", "group");
    this.element.setAttribute("aria-label", text.dock.all);
    this.element.addEventListener("keydown", (event) => {
      const rows = [...this.#rows.values()].map(({ element }) => element);
      const next = step(event.key, rows.indexOf(document.activeElement as HTMLButtonElement), rows.length);
      if (next === undefined) return;
      event.preventDefault();
      rows[next]!.focus();
    });
  }

  show(update: Update, stateOf: (bot: Bot) => BotState): void {
    const key = JSON.stringify(update.teams.map(({ id, name, bots }) => [id, name, bots.map((bot) => bot.id)]));
    if (key !== this.#drawn) {
      this.#drawn = key;
      this.stop();
      this.#rows.clear();
      this.element.replaceChildren(
        ...update.teams.flatMap(({ name, bots }) => {
          const title = el("h3", "", name || text.team.first);
          return [...(update.teams.length > 1 ? [title] : []), ...bots.map((bot) => this.#add(bot))];
        }),
      );
    }
    for (const bot of update.teams.flatMap(({ bots }) => bots)) {
      const { element, face, name, line, status } = this.#rows.get(bot.id)!;
      const { mood, progress } = bot;
      element.dataset.mood = mood;
      face.show(bot, mood, stateOf(bot), progress);
      name.textContent = nameOf(bot);
      line.textContent = currentStep(bot, update);
      line.hidden = line.textContent === "";
      const isCounted = mood === "working" && progress;
      status.textContent = isCounted ? text.dock.progress(progress.done, progress.total) : text.dock.moods[mood];
    }
  }

  /** Nobody sees it any more. */
  stop(): void {
    for (const { face } of this.#rows.values()) face.stop();
  }

  #add({ id }: Bot): HTMLElement {
    const face = new Face();
    const [name, line, status] = [el("b"), el("span", "line"), el("span", "status")];
    const element = button("", "row", () => this.#choose(id));
    element.append(face.element, el("span", "about", name, line), status);
    this.#rows.set(id, { element, face, name, line, status });
    return element;
  }
}
