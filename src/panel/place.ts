/** Below this distance from the end, the user follows what is new. */
const NEAR = 40;

export function isAtEnd({ scrollHeight, scrollTop, clientHeight }: HTMLElement): boolean {
  return scrollHeight - scrollTop - clientHeight < NEAR;
}

/** A place that outlives the page: the message by its number, and how much of it is above. */
export type SavedPlace = { index: number; part: number } | "end";

export interface PlaceKeeper {
  /** Has to be called when something else than scrolling may have changed the place. */
  remember: () => void;
  save: () => SavedPlace;
  restore: (saved: SavedPlace) => void;
}

/**
 * Keeps the place where the user reads while the conversation or its texts change
 * their size, because then its lines break elsewhere.
 */
export function keepPlace(talk: HTMLElement, items: HTMLElement, onSize: () => void): PlaceKeeper {
  const measure = () => `${talk.clientWidth} ${getComputedStyle(talk).fontSize}`;
  let size = measure();
  /** The first message in sight, and how much of it is above. */
  let place: { element: Element; part: number } | "end" | undefined;
  /** Where the last change of the size has led to. */
  let kept: number | undefined;

  const remember = () => {
    const isKnown = place === "end" || place?.element.isConnected;
    // It is too late when the lines are already different. And if the user has not
    // scrolled, rounding would move it a bit every time.
    if (isKnown && (measure() !== size || talk.scrollTop === kept)) return;
    kept = undefined;
    if (isAtEnd(talk)) return void (place = "end");
    const { top } = talk.getBoundingClientRect();
    const element = [...items.children].find((item) => item.getBoundingClientRect().bottom > top);
    if (!element) return void (place = undefined);
    const box = element.getBoundingClientRect();
    place = { element, part: (top - box.top) / box.height };
  };

  const goBack = () => {
    if (place === "end") {
      talk.scrollTop = talk.scrollHeight;
    } else if (place?.element.isConnected) {
      const box = place.element.getBoundingClientRect();
      talk.scrollTop += box.top + place.part * box.height - talk.getBoundingClientRect().top;
    }
    kept = talk.scrollTop;
  };

  // It comes after the layout and before the picture, so nothing jumps. The messages
  // are as wide as the conversation, but do not depend on the height of the field.
  new ResizeObserver(() => {
    if (measure() === size) return;
    size = measure();
    onSize();
    goBack();
  }).observe(items);
  talk.addEventListener("scroll", remember);

  return {
    remember,
    save: () =>
      typeof place === "object" ? { index: [...items.children].indexOf(place.element), part: place.part } : "end",
    restore: (saved) => {
      const element = saved === "end" ? undefined : items.children[saved.index];
      place = element && saved !== "end" ? { element, part: saved.part } : "end";
      goBack();
    },
  };
}
