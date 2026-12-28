import { invoke } from "@tauri-apps/api/core";
import { el } from "./dom";
import { isTextOnly, loadLibrary } from "./library";
import { text } from "./text";
import type { Bot } from "./view";

/** The skills in the settings of a bot. */
export class SkillField {
  readonly element = el("div", "field bot-skills");
  #list = el("div", "choices");
  #note = el("p", "about");
  /** What the bot has now, and what the user wants. */
  #before = new Set<number>();
  #chosen = new Set<number>();
  /** Answers to older questions do not count any more. */
  #request = 0;

  constructor() {
    const title = el("span", "label", text.views.skills);
    title.id = "bot-skills-title";
    this.#list.setAttribute("role", "group");
    this.#list.setAttribute("aria-labelledby", title.id);
    this.element.append(title, this.#list, this.#note);
  }

  /** What a new bot gets. */
  get value(): number[] {
    return [...this.#chosen];
  }

  get isChanged(): boolean {
    return this.#changes().length > 0;
  }

  #changes(): [skill: number, isOn: boolean][] {
    const all = [...new Set([...this.#before, ...this.#chosen])];
    const changed = all.filter((id) => this.#before.has(id) !== this.#chosen.has(id));
    return changed.map((id) => [id, this.#chosen.has(id)]);
  }

  /** Without a bot, it is for a new one. */
  async show(bot: number | undefined): Promise<void> {
    const id = ++this.#request;
    this.element.hidden = true;
    this.#before = new Set();
    this.#chosen = new Set();
    const library = await loadLibrary().catch(() => undefined);
    if (id !== this.#request || !library || library.skills.length === 0) return;
    const own = library.skills.filter((skill) => skill.bots.some((user) => user.bot === bot));
    this.#before = new Set(own.map((skill) => skill.id));
    this.#chosen = new Set(this.#before);
    this.#list.replaceChildren(
      ...library.skills.map((skill) => {
        const input = el("input");
        input.type = "checkbox";
        input.setAttribute("role", "switch");
        input.checked = this.#before.has(skill.id);
        input.addEventListener("change", () => {
          if (input.checked) this.#chosen.add(skill.id);
          else this.#chosen.delete(skill.id);
        });
        const about = el("span", "one-line", skill.description);
        return el("label", "choice", input, el("span", "", el("b", "", skill.name), about));
      }),
    );
    this.element.hidden = false;
  }

  /** Says how much this bot would get. */
  explain(bot: Pick<Bot, "engine" | "role" | "may">): void {
    const isAntigravity = bot.engine === "antigravity";
    this.#note.textContent = isTextOnly(bot) ? [text.skills.reach.text, ...(isAntigravity ? [text.skills.antigravity] : [])].join(" ") : "";
  }

  /** Only what the user has changed, because somebody else may have changed the rest. */
  async save(bot: number): Promise<void> {
    for (const [id, isOn] of this.#changes()) await invoke("assign_skill", { id, bot, isOn }).catch(() => {});
  }
}
