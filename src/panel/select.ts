import { el } from "./dom";
import { icon, type IconName } from "./icons";
import { Popup, step } from "./popup";

export interface Option {
  value: string;
  label: string;
}

/** How long the user may pause while typing the beginning of a name. */
const TYPING = 700;

/**
 * A list to choose one thing from. The focus stays on the button, and the list
 * tells screen readers which option the user has reached.
 */
export class Select {
  /** The button with the list, to be put into the page. */
  readonly element: HTMLElement;
  readonly button: HTMLButtonElement;
  #list = el("div", "options");
  #label = el("span");
  #popup: Popup;
  #options: Option[] = [];
  #value = "";
  /** The option that the user has reached. */
  #active = -1;
  #typed = "";
  #typedAt = 0;
  #onChange: (value: string) => void;

  /** A `<label>` can name it by its ID. */
  constructor(id: string, onChange: (value: string) => void = () => {}, name?: IconName) {
    this.#onChange = onChange;
    this.button = el("button", "", this.#label, icon("choose"));
    if (name) this.button.prepend(icon(name));
    this.button.type = "button";
    this.button.id = id;
    this.button.setAttribute("role", "combobox");
    this.button.setAttribute("aria-haspopup", "listbox");
    this.button.setAttribute("aria-expanded", "false");
    this.button.setAttribute("aria-controls", `${id}-list`);
    this.#list.id = `${id}-list`;
    this.#list.setAttribute("role", "listbox");
    this.#list.popover = "manual";
    this.element = el("span", "select", this.button, this.#list);
    this.#popup = new Popup(this.#list, () => {
      this.button.setAttribute("aria-expanded", "false");
      this.button.removeAttribute("aria-activedescendant");
    });
    this.button.addEventListener("click", () => (this.#popup.isOpen ? this.#popup.close() : this.#open()));
    this.button.addEventListener("blur", () => this.#popup.close());
    this.button.addEventListener("keydown", (event) => {
      if (this.#press(event)) event.preventDefault();
    });
    // The focus stays where it is.
    this.#list.addEventListener("pointerdown", (event) => event.preventDefault());
    this.#list.addEventListener("mousedown", (event) => event.preventDefault());
    this.#list.addEventListener("pointermove", ({ target }) => this.#reach(this.#indexOf(target), false));
    this.#list.addEventListener("click", ({ target }) => this.#choose(this.#indexOf(target)));
  }

  get value(): string {
    return this.#value;
  }

  /** Does not count as a choice of the user. */
  set value(value: string) {
    this.#value = value;
    this.#draw();
  }

  /** The user may be looking at the list. */
  set options(options: Option[]) {
    const reached = this.#options[this.#active]?.value;
    this.#options = options;
    this.#active = options.findIndex(({ value }) => value === reached);
    this.#draw();
  }

  #draw(): void {
    this.#label.textContent = this.#options.find(({ value }) => value === this.#value)?.label ?? "";
    const rows = this.#options.map(({ value, label }, index) => {
      const row = el("div", "option", el("span", "", label));
      row.id = `${this.#list.id}-${index}`;
      row.setAttribute("role", "option");
      row.setAttribute("aria-selected", String(value === this.#value));
      if (value === this.#value) row.append(icon("done"));
      return row;
    });
    this.#list.replaceChildren(...rows);
    if (this.#popup.isOpen) this.#reach(this.#active, true);
  }

  #open(): void {
    // Not every system gives it the focus with a click.
    this.button.focus();
    this.#list.style.minWidth = `${this.button.offsetWidth}px`;
    this.#popup.open(this.button.getBoundingClientRect(), this.button);
    this.button.setAttribute("aria-expanded", "true");
    this.#reach(this.#options.findIndex(({ value }) => value === this.#value), true);
  }

  #indexOf(target: EventTarget | null): number {
    const row = target instanceof Element ? target.closest(".option") : null;
    return row ? [...this.#list.children].indexOf(row) : -1;
  }

  #reach(index: number, isInSight: boolean): void {
    const row = this.#list.children[index];
    if (!row) return;
    this.#active = index;
    for (const other of this.#list.children) other.classList.toggle("active", other === row);
    this.button.setAttribute("aria-activedescendant", row.id);
    if (isInSight) row.scrollIntoView({ block: "nearest" });
  }

  #choose(index: number): void {
    const option = this.#options[index];
    if (!option) return;
    this.#popup.close();
    if (option.value === this.#value) return;
    this.value = option.value;
    this.#onChange(option.value);
  }

  /** Returns whether the key was for the list. */
  #press({ key, ctrlKey, altKey, metaKey, isComposing }: KeyboardEvent): boolean {
    if (ctrlKey || altKey || metaKey || isComposing) return false;
    const { isOpen } = this.#popup;
    const isTyping = this.#typed !== "" && Date.now() - this.#typedAt < TYPING;
    if (key === "Escape") {
      this.#popup.close();
      return isOpen;
    }
    if (key === "Enter" || (key === " " && !isTyping)) {
      if (isOpen) this.#choose(this.#active);
      else this.#open();
      return true;
    }
    const next = step(key, this.#active, this.#options.length);
    if (next !== undefined) {
      if (isOpen) this.#reach(next, true);
      else this.#open();
      return true;
    }
    if (key.length !== 1) return false;
    if (!isOpen) this.#open();
    this.#typed = (isTyping ? this.#typed : "") + key.toLowerCase();
    this.#typedAt = Date.now();
    this.#reach(find(this.#options, this.#typed, this.#active), true);
    return true;
  }
}

/** The next name that begins like this. The same letter again leads further. */
export function find(options: Option[], typed: string, from: number): number {
  const isSame = [...typed].every((letter) => letter === typed[0]);
  const start = isSame ? typed[0]! : typed;
  // Someone who goes on typing may already be at the right one.
  const first = isSame ? from + 1 : Math.max(from, 0);
  for (let offset = 0; offset < options.length; offset += 1) {
    const index = (first + offset) % options.length;
    if (options[index]!.label.toLowerCase().startsWith(start)) return index;
  }
  return -1;
}
