import { invoke } from "@tauri-apps/api/core";

import { button, el, fit } from "../panel/dom";
import { icon, type IconName } from "../panel/icons";
import { isSending } from "../panel/keys";
import { language, text } from "../panel/text";
import type { Question } from "../panel/view";
import { Drafts } from "./drafts";
import { currentStep, describeEntry, nameOf, upper } from "./names";
import type { Bot, Obstacle, Update } from "./view";

/**
 * How long a question has to be there before it can be answered. The card may appear below
 * the mouse, or show another question, just when the user clicks.
 */
const LOOK_FIRST = 700;

const clock = new Intl.DateTimeFormat(language === "polish" ? "pl" : "en", {
  hour: "2-digit",
  minute: "2-digit",
  hourCycle: "h23",
});

export const drafts = new Drafts();

/** Everything about one bot. It stays the same element, so that nobody loses what they write. */
export class Card {
  readonly element = el("div", "card");
  bot: Bot;
  #name = el("h2");
  #status = el("p", "status");
  #task = el("p", "task");
  #now = el("div", "now");
  #progress = el("div", "progress");
  #log = el("ul", "log");
  #actions = el("div", "buttons");
  #field = el("textarea");
  #problem = el("p", "problem");
  /** The app has not said yet whether the bot has got the message. */
  #isSending = false;
  /** Why it has not. */
  #refusal = "";
  #send = round("send", text.send, () => void this.#submit());
  /** Takes the place of the other one, because there is nothing to send now. */
  #stop = round("stop", text.stop, () => void invoke("stop_agent", { tab: this.bot.tab }));
  #drawn = new Map<HTMLElement, string>();
  #lookUntil = 0;
  #asked: number | undefined;
  #timer: number | undefined;
  #close: () => void;

  constructor(bot: Bot, close: () => void) {
    this.bot = bot;
    this.#close = close;
    this.element.setAttribute("role", "dialog");
    this.element.setAttribute("aria-labelledby", "card-name");
    this.#name.id = "card-name";
    this.#log.setAttribute("aria-label", text.dock.log);
    const open = round("open", text.dock.open, () => this.#open());
    const leave = round("failed", text.dock.close, close);
    leave.classList.add("close");
    leave.title = `${text.dock.close} (Esc)`;
    for (const action of [this.#send, this.#stop]) action.classList.add("go");
    this.#field.rows = 1;
    this.#problem.setAttribute("role", "alert");
    this.#field.addEventListener("input", () => {
      drafts.write(this.bot.id, this.#field.value);
      this.#refusal = "";
      this.#showField();
      fit(this.#field);
    });
    this.#field.addEventListener("keydown", (event) => {
      if (!isSending(event, false) || event.isComposing) return;
      event.preventDefault();
      void this.#submit();
    });
    const form = el("div", "message", this.#field, this.#send, this.#stop);
    const head = el("header", "", this.#name, open, leave);
    const about = el("div", "about", this.#status, this.#task, this.#now, this.#progress, this.#log);
    this.element.append(head, about, this.#actions, this.#problem, form);
  }

  /** Has to be in the page already, because it depends on what there is room for. */
  show(bot: Bot, update: Update): void {
    // What was in the way is gone.
    if (this.bot.obstacle && !bot.obstacle) this.#refusal = "";
    this.bot = bot;
    // Also what a bot has not done anything with.
    const draft = drafts.read(bot.id);
    if (draft && !this.#field.value) {
      this.#field.value = draft;
      fit(this.#field);
    }
    const { mood, question } = bot;
    this.element.dataset.mood = mood;
    this.#name.textContent = nameOf(bot);
    const team = update.teams.find(({ bots }) => bots.some(({ id }) => id === bot.id));
    const place = [update.teams.length > 1 && team?.name, bot.tab_name].filter(Boolean).join(" · ");
    this.#draw(this.#status, [mood, place], () => [
      el("span", "dot"),
      el("b", "", text.dock.moods[mood]),
      ...(place ? [el("span", "place", place)] : []),
    ]);
    this.#task.textContent = mood === "free" ? "" : bot.task;
    this.#task.hidden = this.#task.textContent === "";
    const step = currentStep(bot, update);
    this.#draw(this.#now, [question?.id, bot.tab, step], () => (question ? drawQuestion(question) : [el("b", "", step)]));
    this.#now.hidden = !question && step === "";
    this.#showProgress();
    this.#draw(this.#log, bot.entries, () =>
      bot.entries.map((entry) => {
        const line = describeEntry(entry);
        const content = el("span", "", line);
        content.title = line;
        return el("li", "", el("time", "", clock.format(entry.at)), content);
      }),
    );
    this.#log.hidden = bot.entries.length === 0;
    this.#showField();
    this.#showActions();
  }

  /** The room has changed, so a question may fit or not any more. */
  measure(): void {
    this.#showActions();
  }

  focus(): void {
    if (!this.#field.disabled) this.#field.focus();
  }

  /** Says whether the user has begun to write something. */
  get isUsed(): boolean {
    return this.element.contains(document.activeElement) && document.hasFocus();
  }

  /** Nobody sees it any more. */
  stop(): void {
    window.clearTimeout(this.#timer);
  }

  /** Only if something is different, so that nothing blinks or loses the focus. */
  #draw(element: HTMLElement, key: unknown, content: () => Node[]): void {
    const now = JSON.stringify(key);
    if (this.#drawn.get(element) === now) return;
    this.#drawn.set(element, now);
    element.replaceChildren(...content());
  }

  #showProgress(): void {
    const { mood, progress, stopping } = this.bot;
    this.#progress.hidden = mood !== "working" && !(progress && mood === "waiting");
    this.#draw(this.#progress, [progress, stopping], () => {
      if (!progress) return [el("span", "bar wandering")];
      const parts = Array.from({ length: Math.min(progress.total, 40) }, (_, index) => {
        const isDone = index < (progress.done / progress.total) * Math.min(progress.total, 40);
        return el("i", isDone ? "done" : "");
      });
      const label = text.dock.progress(progress.done, progress.total);
      return [el("span", "bar", ...parts), el("span", "count", label)];
    });
  }

  #showField(): void {
    const { mood, obstacle, question } = this.bot;
    const { obstacles } = text.dock;
    let reason = "";
    if (question) reason = obstacles.decide;
    else if (mood === "working") reason = obstacles.working;
    else if (obstacle) reason = obstacles[obstacle];
    const invitation = mood === "waiting" ? text.dock.answer : mood === "free" ? text.dock.task : text.dock.message;
    this.#field.disabled = reason !== "";
    this.#field.placeholder = reason || invitation;
    this.#field.setAttribute("aria-label", this.#field.placeholder);
    // The other place for it is taken by what the user has written.
    const isHidden = this.#field.value !== "" && !this.#isSending;
    const problem = this.#refusal || (isHidden ? reason : "");
    if (this.#problem.textContent !== problem) this.#problem.textContent = problem;
    this.#problem.hidden = problem === "";
    this.#showSend();
  }

  #showSend(): void {
    const { mood, stopping } = this.bot;
    this.#send.disabled = this.#isSending || this.#field.disabled || this.#field.value.trim() === "";
    this.#send.hidden = mood === "working";
    this.#stop.hidden = mood !== "working";
    this.#stop.disabled = stopping;
  }

  #showActions(): void {
    const { mood, question, obstacle } = this.bot;
    if (question?.id !== this.#asked) {
      this.#asked = question?.id;
      this.#lookUntil = Date.now() + LOOK_FIRST;
      window.clearTimeout(this.#timer);
      if (question) this.#timer = window.setTimeout(() => this.#showActions(), LOOK_FIRST);
    }
    const isReady = Date.now() >= this.#lookUntil;
    const isWhole = question ? this.#isWhole() : true;
    this.#draw(this.#actions, [mood, question?.id, obstacle, isReady, isWhole], () => {
      if (question) return this.#drawAnswers(question, isWhole, isReady);
      const open = (label: string) => button(label, "", () => this.#open());
      if (mood === "waiting") return [open(text.dock.open)];
      if (mood === "done") return [open(text.dock.result)];
      if (mood === "failed") return [open(text.dock.problem)];
      return obstacle === "folder" ? [open(text.dock.openPanel)] : [];
    });
    this.#actions.hidden = this.#actions.childElementCount === 0;
  }

  /** The user sees everything that they would allow. */
  #isWhole(): boolean {
    const target = this.#now.querySelector(".target");
    if (!target) return false;
    return target.scrollHeight <= target.clientHeight + 1 && target.scrollWidth <= target.clientWidth + 1;
  }

  /** The same answers as in the panel, but what is for good can only be allowed there. */
  #drawAnswers(question: Question, isWhole: boolean, isReady: boolean): Node[] {
    const { tab } = this.bot;
    const answers = (kind: string, className: string) =>
      question.options
        .filter((option) => option.kind === kind)
        .map(({ id }) => {
          const answer = button(text.choices[kind] ?? kind, className, () => {
            void invoke("answer_question", { tab, question: question.id, choice: id });
          });
          answer.disabled = !isReady;
          return answer;
        });
    const refuse = answers("reject_once", "");
    if (isWhole) return [...answers("allow_once", "primary"), ...refuse];
    const open = button(text.dock.whole, "primary", () => this.#open());
    return [el("p", "help", text.dock.tooLong), open, ...refuse];
  }

  #open(): void {
    void invoke("open_talk", { tab: this.bot.tab, talk: this.bot.talk });
    this.#close();
  }

  /** The text only goes away when the bot has got it. */
  async #submit(): Promise<void> {
    const { id, tab, talk } = this.bot;
    const message = this.#field.value.trim();
    if (!message || this.#send.disabled) return;
    this.#isSending = true;
    // Without losing the focus.
    this.#field.readOnly = true;
    this.#refusal = "";
    this.#showField();
    drafts.send(id, message, Date.now());
    try {
      await invoke("give_task", { tab, talk, text: message });
      this.#field.value = drafts.read(id);
      fit(this.#field);
    } catch (reason) {
      drafts.keep(id);
      this.#refusal = text.dock.obstacles[reason as Obstacle] ?? text.dock.notSent;
    }
    this.#isSending = false;
    this.#field.readOnly = false;
    this.#showField();
  }
}

/** A button that is only an icon. */
function round(name: IconName, label: string, act: () => void): HTMLButtonElement {
  const element = button("", "square", act);
  element.append(icon(name));
  element.title = label;
  element.setAttribute("aria-label", label);
  return element;
}

/** All of it, as in the panel. If there is no room, it cannot be allowed here. */
function drawQuestion({ kind, target, place }: Question): Node[] {
  const lines = [el("b", "", upper(text.questions[kind])), el("pre", "target", target)];
  if (place) lines.push(el("p", "where", `${text.place} ${place}`));
  return lines;
}
