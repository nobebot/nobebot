import { arrange, type GraphNode, type GraphRow } from "./graph";
import { el, settle } from "./dom";
import { step } from "./popup";

/** So many commits are drawn together, or not at all if they are far away. */
const PART = 50;
/** How far away that is. */
const NEAR = "800px 0px";
/** How high a commit is with texts of the usual size, and how far lines are apart. In pixels. */
const HEIGHT = 36;
const LANE = 14;
const EDGE = 12;
/** There is no room for more lines next to each other. The others lie on the last one. */
const LANES = 12;

/** What a line of the list shows. */
export interface Entry extends GraphNode {
  /** Different whenever something else would be drawn. */
  drawn: string;
  mark: "commit" | "merge" | "edge" | "draft";
  draw: () => Node[];
  /** Fills what is below it once it is open. It is called again when something is new. */
  open: (body: HTMLElement) => void;
}

/** A commit that is drawn, or open. It stays the same element, so that nothing jumps when there are new ones. */
interface Row {
  element: HTMLElement;
  head: HTMLButtonElement;
  /** Missing as long as it is closed. */
  body: { element: HTMLElement; content: HTMLElement } | undefined;
  drawn: string;
  /** How high it was when it was drawn the last time. */
  height: number;
}

interface Part {
  element: HTMLElement;
  isNear: boolean;
}

/**
 * The commits below each other with the lines between them. Only what the user can see is in
 * the page, and what is open, so that it can be very long.
 */
export class CommitList {
  readonly element = el("div", "commits");
  readonly #scroller: HTMLElement;
  readonly #rows = new Map<string, Row>();
  readonly #parts: Part[] = [];
  readonly #watcher: IntersectionObserver;
  #entries: Entry[] = [];
  #graph: GraphRow[] = [];
  #lanes = 1;
  #hasMain = false;
  #height = HEIGHT;
  /** The one that the keyboard gets to. */
  #active = "";

  /** `reachEnd` is called when the user comes near the end. */
  constructor(scroller: HTMLElement, label: string, reachEnd: () => void) {
    this.#scroller = scroller;
    this.element.setAttribute("role", "list");
    this.element.setAttribute("aria-label", label);
    this.element.addEventListener("keydown", (event) => this.#press(event));
    this.#watcher = new IntersectionObserver(
      (changes) => {
        for (const { target, isIntersecting } of changes) {
          const index = this.#parts.findIndex(({ element }) => element === target);
          if (index < 0) continue;
          this.#parts[index]!.isNear = isIntersecting;
          this.#fill(index);
          if (isIntersecting && index === this.#parts.length - 1) reachEnd();
        }
      },
      { root: scroller, rootMargin: NEAR },
    );
    window.addEventListener("resize", () => this.show(this.#entries));
  }

  show(entries: Entry[]): void {
    const place = this.#place();
    this.#entries = entries;
    const { rows, lanes, hasMain } = arrange(entries);
    this.#graph = rows;
    this.#hasMain = hasMain;
    this.#lanes = Math.max(1, Math.min(lanes, LANES));
    this.#height = Math.round(HEIGHT * Number(getComputedStyle(document.documentElement).getPropertyValue("--type") || 1));
    this.element.style.setProperty("--commit", `${this.#height}px`);
    this.element.style.setProperty("--graph", `${this.#width()}px`);
    const known = new Set(entries.map(({ id }) => id));
    for (const id of this.#rows.keys()) if (!known.has(id)) this.#rows.delete(id);
    if (!known.has(this.#active)) this.#active = entries[0]?.id ?? "";
    const count = Math.ceil(entries.length / PART);
    while (this.#parts.length < count) this.#add();
    for (const { element } of this.#parts.splice(count)) {
      this.#watcher.unobserve(element);
      element.remove();
    }
    this.#parts.forEach((_, index) => this.#fill(index));
    if (place) this.#restore(place);
  }

  #add(): void {
    const element = el("div");
    element.setAttribute("role", "presentation");
    // The first one is there at once.
    this.#parts.push({ element, isNear: this.#parts.length === 0 });
    this.element.append(element);
    this.#watcher.observe(element);
  }

  #width(): number {
    return EDGE * 2 + (this.#lanes - 1) * LANE;
  }

  /** Draws a part, or leaves room for it. */
  #fill(index: number): void {
    const { element, isNear } = this.#parts[index]!;
    const entries = this.#entries.slice(index * PART, (index + 1) * PART);
    if (isNear || element.contains(document.activeElement)) {
      settle(element, entries.map((entry, at) => this.#draw(entry, this.#graph[index * PART + at]!)));
      element.style.height = "";
      return;
    }
    let height = 0;
    for (const { id } of entries) {
      const row = this.#rows.get(id);
      // Nobody can measure what is not shown.
      if (row?.body) row.height = row.element.offsetHeight || row.height;
      else this.#rows.delete(id);
      height += row?.body ? row.height : this.#height;
    }
    element.replaceChildren();
    element.style.height = `${height}px`;
  }

  #draw(entry: Entry, graph: GraphRow): HTMLElement {
    const row = this.#rows.get(entry.id) ?? this.#create(entry.id);
    row.head.tabIndex = entry.id === this.#active ? 0 : -1;
    const now = JSON.stringify([entry.drawn, entry.mark, entry.isMain, this.#hasMain, graph, this.#lanes, this.#height]);
    if (now === row.drawn) return row.element;
    row.drawn = now;
    row.head.className = `commit ${entry.mark}${entry.isMain ? " main" : ""}`;
    row.head.replaceChildren(drawGraph(graph, entry, this.#hasMain, this.#width(), this.#height), ...entry.draw());
    if (row.body) {
      row.body.element.firstElementChild!.replaceWith(drawRest(graph, this.#hasMain, this.#width()));
      entry.open(row.body.content);
    }
    return row.element;
  }

  #create(id: string): Row {
    const head = el("button", "commit");
    head.type = "button";
    head.setAttribute("aria-expanded", "false");
    head.addEventListener("click", () => {
      this.#reach(id);
      this.#toggle(id);
    });
    const element = el("div", "", head);
    element.setAttribute("role", "listitem");
    const row: Row = { element, head, body: undefined, drawn: "", height: this.#height };
    this.#rows.set(id, row);
    return row;
  }

  #toggle(id: string, isOpen?: boolean): void {
    const row = this.#rows.get(id);
    const index = this.#entries.findIndex((entry) => entry.id === id);
    if (!row || index < 0 || isOpen === (row.body !== undefined)) return;
    if (row.body) {
      row.body.element.remove();
      row.body = undefined;
    } else {
      const content = el("div", "commit-body");
      const element = el("div", "commit-rest", drawRest(this.#graph[index]!, this.#hasMain, this.#width()), content);
      row.body = { element, content };
      row.element.append(element);
      this.#entries[index]!.open(content);
    }
    row.head.setAttribute("aria-expanded", String(row.body !== undefined));
  }

  /** Only one of them can be reached with the tabulator, and the arrow keys lead to the others. */
  #reach(id: string): void {
    const old = this.#rows.get(this.#active);
    if (old) old.head.tabIndex = -1;
    this.#active = id;
    const row = this.#rows.get(id);
    if (row) row.head.tabIndex = 0;
  }

  #press(event: KeyboardEvent): void {
    const { key, target, ctrlKey, altKey, metaKey } = event;
    if (ctrlKey || altKey || metaKey || !(target instanceof Element) || !target.matches(".commit")) return;
    if (key === "ArrowRight" || key === "ArrowLeft") {
      this.#toggle(this.#active, key === "ArrowRight");
      return event.preventDefault();
    }
    const index = this.#entries.findIndex(({ id }) => id === this.#active);
    const next = step(key, index, this.#entries.length);
    if (next === undefined) return;
    event.preventDefault();
    this.#reach(this.#entries[next]!.id);
    this.#bring(next);
    const row = this.#rows.get(this.#active)!;
    row.head.focus({ preventScroll: true });
    row.head.scrollIntoView({ block: "nearest" });
  }

  /** Draws the part with this commit. */
  #bring(index: number): void {
    const part = Math.floor(index / PART);
    if (this.#parts[part]!.isNear) return;
    this.#parts[part]!.isNear = true;
    this.#fill(part);
  }

  /** What the user is looking at, unless they are at the beginning, where new commits come. */
  #place(): { id: string; top: number } | undefined {
    const { top } = this.#scroller.getBoundingClientRect();
    if (!this.element.isConnected || this.element.getBoundingClientRect().top > top - this.#height) return undefined;
    for (const { element } of this.#parts) {
      if (element.getBoundingClientRect().bottom <= top) continue;
      const index = [...element.children].findIndex((row) => row.getBoundingClientRect().bottom > top);
      const id = this.#entries[this.#parts.findIndex((part) => part.element === element) * PART + index]?.id;
      return index < 0 || id === undefined ? undefined : { id, top: element.children[index]!.getBoundingClientRect().top };
    }
    return undefined;
  }

  #restore({ id, top }: { id: string; top: number }): void {
    const index = this.#entries.findIndex((entry) => entry.id === id);
    if (index < 0) return;
    this.#bring(index);
    this.#scroller.scrollTop += this.#rows.get(id)!.element.getBoundingClientRect().top - top;
  }
}

const x = (lane: number) => EDGE + Math.min(lane, LANES - 1) * LANE;

function svg(tag: string, attributes: Record<string, string | number>, ...children: Element[]): SVGElement {
  const element = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const [name, value] of Object.entries(attributes)) element.setAttribute(name, String(value));
  element.append(...children);
  return element;
}

/** The lines at one commit. That of the main branch lies on the others. */
function drawGraph({ lane, above, past, below }: GraphRow, { mark, isMain }: Entry, hasMain: boolean, width: number, height: number): SVGElement {
  const middle = height / 2;
  const lines = { side: "", main: "" };
  for (const other of past) lines[hasMain && other === 0 ? "main" : "side"] += `M${x(other)} 0V${height}`;
  for (const other of above) lines[isMain && other === 0 ? "main" : "side"] += curve(x(other), 0, x(lane), middle);
  for (const other of below) lines[isMain && other === 0 ? "main" : "side"] += curve(x(lane), middle, x(other), height);
  const dot = svg("circle", { cx: x(lane), cy: middle, r: mark === "merge" ? 3 : 4.5 });
  const paths = (["side", "main"] as const).filter((name) => lines[name]).map((name) => svg("path", { class: name, d: lines[name] }));
  return svg("svg", { class: "graph", width, height, viewBox: `0 0 ${width} ${height}`, "aria-hidden": "true" }, ...paths, dot);
}

function curve(fromX: number, fromY: number, toX: number, toY: number): string {
  if (fromX === toX) return `M${fromX} ${fromY}V${toY}`;
  const middle = (fromY + toY) / 2;
  return `M${fromX} ${fromY}C${fromX} ${middle} ${toX} ${middle} ${toX} ${toY}`;
}

/** The lines next to what is below an open commit, however high that is. */
function drawRest({ past, below }: GraphRow, hasMain: boolean, width: number): SVGElement {
  const lines = [...new Set([...past, ...below])].map((lane) => svg("path", { class: hasMain && lane === 0 ? "main" : "side", d: `M${x(lane)} 0V1` }));
  return svg("svg", { class: "graph", width, viewBox: `0 0 ${width} 1`, preserveAspectRatio: "none", "aria-hidden": "true" }, ...lines);
}
