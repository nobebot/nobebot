import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

import type { BotState } from "../animation";
import { follow, slideIn } from "../blur";
import { followScreen } from "../figure";
import { GUEST_LOOK } from "../new-look";
import { button, find } from "../panel/dom";
import { animateIcons, icon } from "../panel/icons";
import { followKeyboard } from "../panel/keyboard";
import { settings, showMotion, showTextSize } from "../panel/own";
import { language, text } from "../panel/text";
import type { Settings } from "../panel/view";
import { Card, drafts } from "./card";
import { Face, moodOf } from "./face";
import { List } from "./list";
import { drawMenu } from "./menu";
import { nameOf } from "./names";
import type { Bot, Mood, NewsAbout, Update } from "./view";
import { forgetParts, setParts, setUpDrag, type Place } from "./window";

/** The mouse may only pass by. */
const OPEN_AFTER = 130;
const CLOSE_AFTER = 350;
/** How long a bubble stays. */
const BUBBLE = 5000;
/** How long the dock stays without being used, if it may hide. */
const HIDE_AFTER = 2500;
/** Between the bar and what belongs to it. */
const GAP = 8;
/** What the bar needs around the bots: its edges, the button for the list, and some air. */
const AROUND = 72;
/** What stands for all agents outside of the panel. */
const GUEST = -1;
/** What the handle shows if several things happen. */
const ORDER: Mood[] = ["waiting", "working", "failed", "done", "free"];
/** Who gets a place if there is not enough room for all. */
const FIRST: Mood[] = ["waiting", "failed", "working", "done", "free"];

const bar = find("bar", HTMLElement);
const box = find("box", HTMLElement);
const bubble = find("bubble", HTMLButtonElement);

interface Seat {
  element: HTMLButtonElement;
  face: Face;
}

/** What is open next to the bar. */
type Open =
  | { kind: "card"; bot: number; card: Card; isPinned: boolean }
  | { kind: "guest" }
  | { kind: "list"; list: List }
  | { kind: "menu" };

let update: Update = { team: 0, teams: [] };
let isLoaded = false;
let states: Partial<Record<number, Partial<Record<number, BotState>>>> = {};
let guest: BotState = "sleeping";
/** All bots show this instead of what they do. Only with `--demo`. */
let demo: BotState | null = null;
let place: Place = { x: innerWidth / 2, y: innerHeight / 2, is_fixed: false };
let open: Open | undefined;
let isDragging = false;
let isAsleep = false;
let isPointed = false;
/** It has just been opened, and has no place yet. */
let isBoxNew = false;
const seats = new Map<number, Seat>();
const news: NewsAbout[] = [];
const timers: Partial<Record<"open" | "close" | "bubble" | "hide", number>> = {};

const more = button("", "square more", () => {
  if (wasDragged()) return;
  if (open?.kind === "list") close();
  else openList();
});
const arrow = icon("down");
more.append(arrow);
more.setAttribute("aria-haspopup", "true");
bar.append(more);
bar.setAttribute("aria-label", text.dock.label);

function later(name: keyof typeof timers, act: () => void, delay: number): void {
  window.clearTimeout(timers[name]);
  timers[name] = window.setTimeout(act, delay);
}

function allBots(): Bot[] {
  return update.teams.flatMap(({ bots }) => bots);
}

function botOf(id: number): Bot | undefined {
  return allBots().find((bot) => bot.id === id);
}

function stateOf({ id, tab }: Bot): BotState {
  return states[tab]?.[id] ?? "idle";
}

/**
 * The team that the user has chosen, and whoever does or needs something in the others.
 * First those for whom there is room, and then the rest.
 */
function chosenBots(): [Bot[], Bot[]] {
  const isShown = (bot: Bot) => bot.mood !== "free" || (open?.kind === "card" && open.bot === bot.id);
  const bots = update.teams.flatMap(({ id, bots }) => (id === update.team ? bots : []));
  bots.push(...update.teams.flatMap(({ id, bots }) => (id === update.team ? [] : bots.filter(isShown))));
  const side = parseFloat(getComputedStyle(bar).getPropertyValue("--seat")) || 60;
  // The window is never larger than the screen.
  const room = Math.floor(((isUpright() ? innerHeight : innerWidth) - AROUND) / side);
  const most = Math.max(1, room - (guest === "sleeping" ? 0 : 1));
  if (bots.length <= most) return [bots, []];
  // Everybody keeps their place, but whoever needs the user is always there.
  const rank = (bot: Bot) => FIRST.indexOf(bot.mood);
  const kept = new Set([...bots].sort((a, b) => rank(a) - rank(b)).slice(0, most));
  return [bots.filter((bot) => kept.has(bot)), bots.filter((bot) => !kept.has(bot))];
}

function isUpright(): boolean {
  return settings.dock_edge === "left" || settings.dock_edge === "right";
}

// The bar.

function draw(): void {
  if (!isLoaded) return;
  const [bots, others] = chosenBots();
  const ids = bots.map(({ id }) => id);
  if (guest !== "sleeping") ids.push(GUEST);
  for (const [id, { element, face }] of seats) {
    if (ids.includes(id)) continue;
    face.stop();
    element.remove();
    seats.delete(id);
  }
  ids.forEach((id, index) => {
    const seat = seats.get(id) ?? addSeat(id);
    if (bar.children[index] !== seat.element) bar.insertBefore(seat.element, bar.children[index] ?? more);
    const bot = bots[index];
    const mood = demo ? moodOf(demo) : bot ? bot.mood : moodOf(guest);
    const state = demo ?? (bot ? stateOf(bot) : guest);
    seat.face.show(bot ?? GUEST_LOOK, mood, state, demo ? null : bot?.progress);
    seat.element.dataset.mood = mood;
    const name = bot ? nameOf(bot) : text.dock.guest;
    seat.element.setAttribute("aria-label", `${name}: ${text.dock.moods[mood]}`);
  });
  const hidden = allBots().filter(({ id }) => !ids.includes(id));
  more.dataset.mood = FIRST.find((mood) => hidden.some((bot) => bot.mood === mood)) ?? "free";
  more.classList.toggle("counts", others.length > 0);
  more.replaceChildren(others.length > 0 ? `+${others.length}` : arrow);
  more.title = others.length > 0 ? text.dock.hidden(others.length) : text.dock.all;
  more.setAttribute("aria-label", more.title);
  bar.dataset.mood = demo ? moodOf(demo) : topMood([...allBots().map(({ mood }) => mood), moodOf(guest)]);
  bar.hidden = false;
  refresh();
  rest();
}

function topMood(moods: Mood[]): Mood {
  return ORDER.find((mood) => moods.includes(mood)) ?? "free";
}

function addSeat(id: number): Seat {
  const face = new Face();
  const element = button("", "seat", () => {
    if (wasDragged()) return;
    if (open?.kind === "card" && open.bot === id && open.isPinned) close();
    else if (id !== GUEST) openCard(id, true);
  });
  element.append(face.element);
  element.addEventListener("pointerenter", () => {
    if (isDragging || !canPeek()) return;
    // Quicker if the user looks from one to the next.
    const delay = open ? 40 : OPEN_AFTER;
    later("open", () => canPeek() && (id === GUEST ? openGuest() : openCard(id, false)), delay);
  });
  element.addEventListener("pointerleave", () => window.clearTimeout(timers.open));
  const seat = { element, face };
  seats.set(id, seat);
  return seat;
}

/** Whether a card may come only because the mouse is there. */
function canPeek(): boolean {
  if (!open || open.kind === "guest") return true;
  return open.kind === "card" && !open.isPinned && !open.card.isUsed;
}

// What is next to it.

function openCard(id: number, isPinned: boolean): void {
  const bot = botOf(id);
  if (!bot) return;
  if (open?.kind === "card" && open.bot === id) {
    open.isPinned ||= isPinned;
  } else {
    close();
    const card = new Card(bot, close);
    open = { kind: "card", bot: id, card, isPinned };
    box.replaceChildren(card.element);
    box.hidden = false;
  isBoxNew = true;
  }
  box.classList.toggle("pinned", open.isPinned);
  hideBubble();
  draw();
  if (isPinned) {
    void invoke("focus_dock");
    open.card.focus();
  }
}

function openGuest(): void {
  close();
  open = { kind: "guest" };
  const name = document.createElement("h2");
  name.textContent = text.dock.guest;
  const help = document.createElement("p");
  help.textContent = text.dock.guestHelp;
  const card = document.createElement("div");
  card.className = "card";
  card.append(name, help);
  box.replaceChildren(card);
  box.hidden = false;
  isBoxNew = true;
  arrange();
}

function openList(): void {
  close();
  hideBubble();
  const list = new List((id) => openCard(id, true));
  open = { kind: "list", list };
  box.replaceChildren(list.element);
  box.hidden = false;
  isBoxNew = true;
  more.setAttribute("aria-expanded", "true");
  void invoke("focus_dock");
  refresh();
}

async function openMenu(): Promise<void> {
  const menu = await drawMenu(close);
  close();
  hideBubble();
  open = { kind: "menu" };
  box.replaceChildren(menu);
  box.hidden = false;
  isBoxNew = true;
  arrange();
  void invoke("focus_dock");
  menu.querySelector("button")!.focus();
}

function close(): void {
  window.clearTimeout(timers.open);
  window.clearTimeout(timers.close);
  if (!open) return;
  const last = open;
  open = undefined;
  if (last.kind === "card") {
    last.card.stop();
    // Whoever has opened it on purpose knows now how it went.
    const { mood, tab } = last.card.bot;
    if (last.isPinned && (mood === "done" || mood === "failed")) void invoke("mark_seen", { tab });
  } else if (last.kind === "list") {
    last.list.stop();
    more.removeAttribute("aria-expanded");
  }
  box.hidden = true;
  box.classList.remove("pinned");
  box.replaceChildren();
  draw();
  showNextBubble();
}

/** Shows what is new in what is open. */
function refresh(): void {
  if (open?.kind === "card") {
    const bot = botOf(open.bot);
    if (!bot) return close();
    arrange();
    open.card.show(bot, update);
    // What there is to see decides where it has to be.
    arrange();
    open.card.measure();
  } else if (open?.kind === "list") {
    open.list.show(update, stateOf);
  }
  arrange();
}

// Bubbles.

function announce(about: NewsAbout): void {
  const index = news.findIndex(({ bot }) => bot === about.bot);
  if (index >= 0) news.splice(index, 1);
  news.push(about);
  // The bot may only get a place in the bar with the next update.
  window.setTimeout(showNextBubble, 120);
}

function showNextBubble(): void {
  if (!bubble.hidden || isDragging || news.length === 0) return;
  // The user sees it there.
  if (open?.kind === "list" || open?.kind === "menu") return;
  const about = news.shift()!;
  const bot = botOf(about.bot);
  if (!bot || (open?.kind === "card" && open.bot === about.bot)) return showNextBubble();
  // The card of somebody else is more important, and the ring stays.
  if (open) return;
  wake();
  const mood = ({ question: "waiting", permission: "waiting", done: "done", failed: "failed" } as const)[about.news];
  bubble.dataset.mood = mood;
  bubble.dataset.bot = String(about.bot);
  const name = document.createElement("b");
  name.textContent = nameOf(bot);
  const what = document.createElement("span");
  what.textContent = text.dock.news[about.news];
  bubble.replaceChildren(name, what);
  bubble.hidden = false;
  arrange();
  later("bubble", () => {
    hideBubble();
    showNextBubble();
  }, BUBBLE);
}

function hideBubble(): void {
  window.clearTimeout(timers.bubble);
  if (bubble.hidden) return;
  bubble.hidden = true;
  arrange();
  rest();
}

bubble.setAttribute("aria-live", "polite");
bubble.addEventListener("click", () => openCard(Number(bubble.dataset.bot), true));

// Where everything is.

function arrange(): void {
  const upright = isUpright();
  bar.classList.toggle("upright", upright);
  document.documentElement.dataset.size = settings.dock_size;
  const [width, height] = [bar.offsetWidth, bar.offsetHeight];
  // Whole pixels, so that the pictures stay sharp.
  const left = Math.round(place.x - width / 2);
  const top = Math.round(place.y - height / 2);
  move(bar, left, top);
  // To the side with more room.
  const isFirst = upright ? place.x > innerWidth / 2 : place.y >= innerHeight / 2;
  bar.dataset.opens = upright ? (isFirst ? "left" : "right") : isFirst ? "up" : "down";

  const parts = [bar.getBoundingClientRect()];
  const put = (element: HTMLElement, anchor: Element) => {
    if (element.hidden) return;
    const target = isAsleep ? bar.getBoundingClientRect() : anchor.getBoundingClientRect();
    const room = upright
      ? innerHeight
      : isFirst
        ? top - GAP
        : innerHeight - top - height - GAP;
    element.style.maxHeight = `${Math.floor(room)}px`;
    const [w, h] = [element.offsetWidth, element.offsetHeight];
    const inside = (wanted: number, size: number, all: number) => Math.round(Math.max(0, Math.min(wanted, all - size)));
    const x = upright
      ? isFirst
        ? left - GAP - w
        : left + width + GAP
      : inside(target.left + target.width / 2 - w / 2, w, innerWidth);
    const y = upright
      ? inside(target.top + target.height / 2 - h / 2, h, innerHeight)
      : isFirst
        ? top - GAP - h
        : top + height + GAP;
    move(element, x, y);
    // With the gap, so that the mouse can get there.
    parts.push(
      upright
        ? new DOMRect(isFirst ? x : x - GAP, y, w + GAP, h)
        : new DOMRect(x, isFirst ? y : y - GAP, w, h + GAP),
    );
  };
  const seat = (id: number) => seats.get(id)?.element ?? more;
  put(box, open?.kind === "card" ? seat(open.bot) : open?.kind === "guest" ? seat(GUEST) : more);
  put(bubble, seat(Number(bubble.dataset.bot)));
  for (const [id, { element }] of seats) {
    element.classList.toggle("open", (open?.kind === "card" && open.bot === id) || (open?.kind === "guest" && id === GUEST));
  }
  setParts(parts);
  if (!isBoxNew || box.hidden) return;
  isBoxNew = false;
  slideIn(box, ({ up: "down", down: "up", left: "right", right: "left" } as const)[bar.dataset.opens as "up"]);
}

function move(element: HTMLElement, x: number, y: number): void {
  element.style.left = `${x}px`;
  element.style.top = `${y}px`;
}

async function settle(): Promise<void> {
  if (bar.hidden) return;
  const now = await invoke<Place | null>("place_dock", { width: bar.offsetWidth, height: bar.offsetHeight });
  if (now && !isDragging) place = now;
  arrange();
}

const wasDragged = setUpDrag(bar, {
  place: () => place,
  begin: () => {
    isDragging = true;
    close();
    hideBubble();
    document.documentElement.classList.add("dragging");
  },
  move: (now) => {
    place = now;
    arrange();
  },
  step: (x, y) => follow(bar, x, y),
  end: () => {
    isDragging = false;
    document.documentElement.classList.remove("dragging");
    arrange();
    showNextBubble();
    rest();
  },
});

// Hiding when nobody uses it.

/** From where the bar comes when it was hidden. */
const FROM = { bottom: "down", top: "up", left: "left", right: "right" } as const;

function wake(): void {
  window.clearTimeout(timers.hide);
  timers.hide = undefined;
  if (!isAsleep) return;
  isAsleep = false;
  bar.classList.remove("asleep");
  arrange();
  // While it moves, it is not where it can be clicked.
  slideIn(bar, FROM[settings.dock_edge], arrange);
}

/** Goes to sleep after a while, if the user wants that and nobody needs them. */
function rest(): void {
  const mayHide = () =>
    settings.dock_hides && !isPointed && !open && bubble.hidden && !isDragging && bar.dataset.mood !== "waiting" && !demo;
  if (!mayHide()) return wake();
  if (isAsleep) return;
  // Not anew with every update.
  if (timers.hide !== undefined) return;
  timers.hide = window.setTimeout(() => {
    timers.hide = undefined;
    if (!mayHide()) return;
    isAsleep = true;
    bar.classList.add("asleep");
    arrange();
  }, HIDE_AFTER);
}

function point(isOn: boolean): void {
  if (isOn === isPointed) return;
  isPointed = isOn;
  window.clearTimeout(isOn ? timers.close : timers.open);
  if (isOn) return wake();
  later("close", () => {
    if (isDragging) return;
    if (open && canPeek()) close();
    rest();
  }, CLOSE_AFTER);
}

const page = document.documentElement;
// Not every system lets the mouse through the empty parts at once.
document.addEventListener("pointerover", ({ target }) => point(target !== page && target !== document.body));
page.addEventListener("pointerleave", () => point(false));
// Whoever clicks into the card wants it to stay.
box.addEventListener("pointerdown", () => {
  if (open?.kind !== "card") return;
  void invoke("focus_dock");
  open.isPinned = true;
  box.classList.add("pinned");
});
document.addEventListener("contextmenu", (event) => {
  event.preventDefault();
  if (bar.contains(event.target as Node)) void openMenu();
});
document.addEventListener("keydown", (event) => {
  if (event.key !== "Escape") return;
  close();
  hideBubble();
});
window.addEventListener("blur", () => {
  if (open?.kind === "menu" || open?.kind === "list") close();
});
// There may be room for more or fewer bots.
window.addEventListener("resize", draw);

followScreen();
followKeyboard();
animateIcons();
showTextSize();
showMotion();
new ResizeObserver(() => void settle()).observe(bar);
// A message may need more lines.
new ResizeObserver(arrange).observe(box);

// Listen first, so that no change is lost between the calls.
await listen<Update>("dock", ({ payload }) => {
  update = payload;
  isLoaded = true;
  drafts.follow(allBots());
  draw();
});
await listen<typeof states>("team-state", ({ payload }) => {
  states = payload;
  draw();
});
await listen<BotState>("guest-state", ({ payload }) => {
  guest = payload;
  if (guest === "sleeping" && open?.kind === "guest") close();
  draw();
});
await listen<BotState>("demo-state", ({ payload }) => {
  demo = payload;
  draw();
});
await listen<NewsAbout>("dock-news", ({ payload }) => announce(payload));
await listen("dock-changed", async () => {
  const now = await invoke<Settings>("settings");
  const isOther = now.profile.id !== settings.profile.id;
  Object.assign(settings, now);
  // Everything is drawn in it.
  if (isOther || (now.language && now.language !== language)) return location.reload();
  forgetParts();
  showTextSize();
  showMotion();
  draw();
  await settle();
});
states = await invoke("team_state");
guest = await invoke("guest_state");
demo = await invoke("demo_state");
await invoke("dock_ready");
