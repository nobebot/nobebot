import type { Card, FolderChanges } from "./view";

/** So many done cards are shown. Must match `RECENT` in src-tauri/src/panel/office/cards.rs. */
export const RECENT = 10;

/** The cards of a folder, as Changes shows them. */
export interface Sorted {
  /** Those that somebody works on, and then those that the user has to check. */
  open: Card[];
  /** What the user has accepted. The last one comes first, as on the board. */
  done: Card[];
  /** How many done cards are not shown, because there are newer ones. */
  older: number;
  /** How many the user does not see, because they are of other teams. */
  others: number;
}

/** With a team, only its cards. The wanted one is there in any case, however old it is. */
export function sortCards(cards: Card[], team: number | null, wanted: number | null): Sorted {
  const known = cards.filter(({ column }) => column !== "queue");
  const own = known.filter((card) => team === null || card.team === team || card.id === wanted);
  const of = (name: Card["column"]) => own.filter(({ column }) => column === name);
  const done = of("done").reverse();
  const shown = done.filter(({ id }, index) => index < RECENT || id === wanted);
  return {
    open: [...of("progress"), ...of("review")],
    done: shown,
    older: done.length - shown.length,
    others: known.length - own.length,
  };
}

/** Whether there is nothing at all to show, and git has nothing more to say. */
export function isUnchanged(folder: FolderChanges, cards: Card[]): boolean {
  const isKnown = folder.source === "git" || folder.source === "chats";
  return isKnown && folder.size.files === 0 && cards.every(({ column }) => column === "queue");
}
