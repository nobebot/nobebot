import { drawFile, drawLinesOf } from "./diff";
import { el, settle } from "./dom";
import { text } from "./text";
import type { Change, Diff } from "./view";

/** The panel shows no more files below each other. */
const MOST = 300;

/** A file. What is different in it is below it, if the user wants to see that. */
interface Leaf {
  element: HTMLLIElement;
  drawn: string;
  /** Missing as long as it is closed. */
  lines: HTMLElement | undefined;
  shown: string;
  /** Answers to older questions do not count any more. */
  request: number;
}

/** Files that open in their place. They stay the same elements, so that nothing jumps while a bot goes on. */
export class FileFolds {
  readonly element = el("ul");
  readonly #leaves = new Map<string, Leaf>();
  readonly #load: (path: string) => Promise<Diff | null>;

  constructor(load: (path: string) => Promise<Diff | null>) {
    this.#load = load;
  }

  /** Returns how many do not fit. */
  show(files: Change[]): number {
    const shown = files.slice(0, MOST);
    for (const path of this.#leaves.keys()) if (!shown.some((file) => file.path === path)) this.#leaves.delete(path);
    settle(this.element, shown.map((file) => this.#draw(file)));
    return files.length - shown.length;
  }

  #draw(file: Change): HTMLElement {
    const leaf: Leaf = this.#leaves.get(file.path) ?? { element: el("li"), drawn: "", lines: undefined, shown: "", request: 0 };
    this.#leaves.set(file.path, leaf);
    const now = JSON.stringify(file);
    if (now !== leaf.drawn) {
      leaf.drawn = now;
      const old = leaf.element.firstElementChild;
      const row = drawFile(file, () => this.#toggle(file, leaf));
      row.setAttribute("aria-expanded", String(leaf.lines !== undefined));
      const isFocused = old !== null && old === document.activeElement;
      if (old) old.replaceWith(row);
      else leaf.element.append(row);
      if (isFocused) row.focus();
    }
    // The words may be different, even if there are as many lines as before.
    if (leaf.lines) void this.#loadLines(file, leaf);
    return leaf.element;
  }

  #toggle(file: Change, leaf: Leaf): void {
    if (leaf.lines) {
      leaf.lines.remove();
      leaf.lines = undefined;
      leaf.shown = "";
    } else {
      leaf.lines = el("div", "diff", el("p", "quiet", text.changes.loading));
      leaf.lines.tabIndex = 0;
      leaf.element.append(leaf.lines);
      void this.#loadLines(file, leaf);
    }
    leaf.element.firstElementChild!.setAttribute("aria-expanded", String(leaf.lines !== undefined));
  }

  async #loadLines(file: Change, leaf: Leaf): Promise<void> {
    const place = leaf.lines;
    const request = ++leaf.request;
    const nodes = await drawLinesOf(file, () => this.#load(file.path));
    if (!place || leaf.lines !== place || leaf.request !== request) return;
    const box = el("div", "", ...nodes);
    // Whoever is reading stays where they are.
    if (box.innerHTML === leaf.shown) return;
    leaf.shown = box.innerHTML;
    place.replaceChildren(...box.childNodes);
  }
}
