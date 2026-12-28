import { text } from "./text";
import type { Update } from "./view";
import { currentView, markView, onView } from "./views";

let view: Update | undefined;
/** Something has ended in the shown conversation while the user was in another view. */
let isUnseen = false;

/** The dot at the chat in the bar on the left, about whatever the user does not see there. */
export function setUpChatNews(): void {
  onView(draw);
}

export function showChatNews(update: Update): void {
  const before = view;
  view = update;
  if (before && currentView() !== "chat") {
    const isSame = before.tab === update.tab;
    const hasEnded = before.phase !== "ready" && update.phase === "ready";
    // Going to another tab counts as having read it, but only the chat shows what is there.
    const wasNews = before.teams.find(({ id }) => id === update.team)?.talk.news;
    if (isSame ? hasEnded : wasNews) isUnseen = true;
  }
  draw();
}

function draw(): void {
  const isShown = currentView() === "chat";
  if (isShown) isUnseen = false;
  if (!view) return;
  const { teams, team, tabs, tab, talk, place, card } = view;
  /** The question is right there. */
  const isInSight = (id: number) => isShown && id === tab && talk === place;
  const own = tabs.filter((one) => one.card === null);
  const others = teams.filter(({ id }) => id !== team);
  const isWaiting = own.some(({ id, waiting }) => waiting && !isInSight(id)) || others.some((one) => one.talk.waiting);
  const isNew = (isUnseen && card === null) || own.some(({ news }) => news) || others.some((one) => one.talk.news);
  const { waiting, news } = text.tabs.states;
  markView("chat", 0, isWaiting ? waiting : isNew ? news : "", isWaiting);
}
