import { avatar } from "../figure";
import { defaultName } from "./cast";
import { el } from "./dom";
import { isCalm } from "./own";
import { language, text } from "./text";
import type { Stats, Tokens } from "./view";

/** How many weeks the calendar shows. */
const WEEKS = 26;
/** How many shades there are for days with messages. */
const LEVELS = 4;
const DAY = 24 * 60 * 60 * 1000;
/** How far the bubble stays away from its day, and from the edge of the window. */
const GAP = 8;
const EDGE = 8;

export const locale = { polish: "pl", english: "en-GB" }[language];
export const numbers = new Intl.NumberFormat(locale);
export const short = new Intl.NumberFormat(locale, { notation: "compact", maximumFractionDigits: 1 });
// The days come without a time, so they have to stay in one zone.
const dates = new Intl.DateTimeFormat(locale, { dateStyle: "full", timeZone: "UTC" });
const months = new Intl.DateTimeFormat(locale, { month: "short", timeZone: "UTC" });

export function sumOf({ input, cached, written, output }: Tokens): number {
  return input + cached + written + output;
}

/** Says what happened on the day that the mouse or the keyboard is at. */
const bubble = el("div", "hint day");
bubble.setAttribute("aria-hidden", "true");
bubble.popover = "manual";
document.body.append(bubble);

/** The days of the last half year. Every column is a week, which begins on Monday. */
export function calendar(stats: Stats): HTMLElement {
  const today = Date.parse(stats.today);
  const weekday = (new Date(today).getUTCDay() + 6) % 7;
  const first = today - (weekday + 7 * (WEEKS - 1)) * DAY;
  const most = Math.max(1, ...Object.values(stats.days).map((count) => count ?? 0));
  const cells = el("div", "cells");
  const names = el("div", "months");
  const days: { cell: HTMLElement; time: number }[] = [];
  let active = 0;
  let month = -1;
  for (let week = 0; week < WEEKS; week++) {
    const monday = new Date(first + week * 7 * DAY);
    const name = el("span");
    if (monday.getUTCMonth() !== month) {
      month = monday.getUTCMonth();
      // The first one may have no room before the next.
      if (week > 0 || monday.getUTCDate() <= 14) name.textContent = months.format(monday);
    }
    names.append(name);
    for (let day = 0; day < 7; day++) {
      const time = monday.getTime() + day * DAY;
      const cell = el("i");
      if (time > today) cell.className = "later";
      else {
        const count = stats.days[dateOf(time)] ?? 0;
        if (count > 0) active += 1;
        cell.className = isKnown(stats, time) ? `level-${Math.ceil((LEVELS * count) / most)}` : "unknown";
        cell.id = `day-${days.length}`;
        cell.setAttribute("role", "option");
        days.push({ cell, time });
      }
      cells.append(cell);
    }
  }
  cells.tabIndex = 0;
  cells.setAttribute("role", "listbox");
  cells.setAttribute("aria-label", text.stats.calendarLabel(active));
  explore(cells, days, stats);
  const shades = Array.from({ length: LEVELS + 1 }, (_, level) => el("i", `level-${level}`));
  const legend = el("p", "legend", text.stats.less, ...shades, text.stats.more);
  legend.setAttribute("aria-hidden", "true");
  return el("div", "setting stacked", el("b", "", text.stats.calendar), el("div", "calendar", names, cells), legend);
}

function dateOf(time: number): string {
  return new Date(time).toISOString().slice(0, 10);
}

/** Nobody knows how it was before the app has counted. */
function isKnown({ since, days }: Stats, time: number): boolean {
  const date = dateOf(time);
  return date >= since || (days[date] ?? 0) > 0;
}

/** A frame around one day, which slides to the next one, and the bubble that goes with it. */
function explore(cells: HTMLElement, days: { cell: HTMLElement; time: number }[], stats: Stats): void {
  const frame = el("div", "frame");
  cells.append(frame);
  /** Where the frame is. It stays there when the user leaves, for the keyboard. */
  let current = days.length - 1;
  let isShown = false;

  const place = () => {
    const { cell } = days[current]!;
    frame.style.translate = `${cell.offsetLeft}px ${cell.offsetTop}px`;
    const { left, top, bottom, width } = cell.getBoundingClientRect();
    const { offsetWidth, offsetHeight } = bubble;
    const x = Math.max(EDGE, Math.min(left + (width - offsetWidth) / 2, innerWidth - offsetWidth - EDGE));
    const above = top - GAP - offsetHeight;
    const y = above >= EDGE ? above : Math.min(bottom + GAP, innerHeight - offsetHeight - EDGE);
    bubble.style.translate = `${Math.round(x)}px ${Math.round(y)}px`;
  };

  const show = (index: number) => {
    if (isShown && index === current) return;
    days[current]!.cell.removeAttribute("aria-selected");
    current = index;
    const { cell, time } = days[current]!;
    cell.setAttribute("aria-selected", "true");
    cell.setAttribute("aria-label", describe(stats, time));
    cells.setAttribute("aria-activedescendant", cell.id);
    bubble.replaceChildren(...drawDay(stats, time));
    if (isShown) return place();
    isShown = true;
    // It begins at this day, and does not come from the last one.
    for (const element of [frame, bubble]) element.classList.add("still");
    bubble.showPopover();
    place();
    void frame.offsetWidth;
    for (const element of [frame, bubble]) element.classList.remove("still");
    frame.classList.add("shown");
    if (!isCalm()) bubble.animate({ opacity: [0, 1] }, { duration: 90, easing: "ease-out" });
  };

  const hide = () => {
    if (!isShown) return;
    isShown = false;
    frame.classList.remove("shown");
    if (bubble.matches(":popover-open")) bubble.hidePopover();
  };

  /** Also between two days, so that nothing flickers there. */
  const follow = ({ clientX, clientY }: PointerEvent) => {
    const box = cells.getBoundingClientRect();
    // Every column has all seven days, also those that are still to come.
    const [first, second] = cells.children as unknown as HTMLElement[];
    const step = second!.offsetTop - first!.offsetTop;
    const gap = step - first!.offsetHeight;
    const at = (way: number, most: number) => Math.max(0, Math.min(Math.floor((way + gap / 2) / step), most));
    const index = at(clientX - box.left, WEEKS - 1) * 7 + at(clientY - box.top, 6);
    // Later days have nothing to say.
    if (index < days.length) show(index);
  };
  const byKeyboard = () => document.activeElement === cells && document.documentElement.classList.contains("keys");

  cells.addEventListener("pointermove", follow);
  cells.addEventListener("pointerdown", follow);
  cells.addEventListener("pointerleave", hide);
  cells.addEventListener("focus", () => {
    if (byKeyboard()) show(current);
  });
  cells.addEventListener("blur", hide);
  cells.addEventListener("keydown", (event) => {
    const { key, ctrlKey, altKey, metaKey } = event;
    if (ctrlKey || altKey || metaKey) return;
    const step = { ArrowLeft: -7, ArrowRight: 7, ArrowUp: -1, ArrowDown: 1, Home: -current, End: days.length }[key];
    if (step === undefined) return;
    event.preventDefault();
    const next = current + step;
    // A week more would leave the calendar, but the end of it is still a step.
    const isTooFar = Math.abs(step) === 7 && (next < 0 || next >= days.length);
    show(isTooFar ? current : Math.max(0, Math.min(next, days.length - 1)));
  });

  // The settings may scroll or close below it. They draw it again with the next visit.
  const listeners = new AbortController();
  const look = () => {
    if (!cells.isConnected) listeners.abort();
    if (!isShown) return;
    if (!cells.isConnected || !byKeyboard()) return hide();
    const seen = cells.closest(".sheet")?.getBoundingClientRect();
    const { top, bottom } = days[current]!.cell.getBoundingClientRect();
    if (seen && (bottom < seen.top || top > seen.bottom)) hide();
    else place();
  };
  for (const [event, act] of [["scroll", look], ["resize", look], ["close", hide]] as const) {
    window.addEventListener(event, act, { capture: true, signal: listeners.signal });
  }
}

/** What is known about a day. What the app has not written down is left out. */
function factsOf(stats: Stats, time: number): [label: string, value: string][] {
  const date = dateOf(time);
  const { labels } = text.stats;
  const facts: [string, string][] = [[labels.messages, numbers.format(stats.days[date] ?? 0)]];
  if (stats.work_since === null || date < stats.work_since) return facts;
  const work = stats.work[date];
  facts.push([labels.turns, numbers.format(work?.turns ?? 0)]);
  if (work?.tokens) facts.push([labels.tokens, short.format(sumOf(work.tokens))]);
  return facts;
}

function botOf(stats: Stats, time: number) {
  const bot = stats.work[dateOf(time)]?.bot;
  return bot ? { look: bot, name: bot.name || defaultName(bot.role) } : undefined;
}

function drawDay(stats: Stats, time: number): HTMLElement[] {
  const date = el("b", "", dates.format(time));
  if (!isKnown(stats, time)) return [date, el("p", "", text.stats.notCounted)];
  const rows = factsOf(stats, time).map(([label, value]) => el("div", "", el("dt", "", label), el("dd", "", value)));
  const bot = botOf(stats, time);
  if (bot) rows.push(el("div", "", el("dt", "", text.stats.labels.bot), el("dd", "", avatar(bot.look), bot.name)));
  return [date, el("dl", "", ...rows)];
}

/** The same for screen readers. */
function describe(stats: Stats, time: number): string {
  const date = dates.format(time);
  if (!isKnown(stats, time)) return `${date}: ${text.stats.notCounted}`;
  const facts = factsOf(stats, time);
  const bot = botOf(stats, time);
  if (bot) facts.push([text.stats.labels.bot, bot.name]);
  return `${date}. ${facts.map(([label, value]) => `${label}: ${value}`).join(", ")}`;
}
