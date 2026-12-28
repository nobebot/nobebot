import { button, el, keepFocus } from "./dom";
import { hint } from "./hint";
import { icon, type IconName } from "./icons";
import { Select } from "./select";
import { text } from "./text";

/** Settings that belong together, as a card. What there is to know about all of them is below it. */
export function group(title: string, help: string, ...rows: HTMLElement[]): HTMLElement {
  const head = el("h4", "", title);
  const box = el("div", "group", ...rows);
  const element = el("div", "with-title", head, box, ...(help ? [el("p", "about", help)] : []));
  head.hidden = !title;
  return element;
}

/** A few choices next to each other, of which one is chosen. `show` marks another one without calling `act`. */
export function segments<Name extends string>(
  label: string,
  options: Record<Name, string>,
  chosen: Name,
  act: (name: Name) => void,
): { element: HTMLElement; show: (name: Name) => void } {
  const names = Object.keys(options) as Name[];
  const buttons = names.map((name) => {
    const element = button(options[name], "", () => choose(name));
    element.setAttribute("role", "radio");
    return element;
  });
  const show = (name: Name) => {
    chosen = name;
    buttons.forEach((element, index) => {
      element.setAttribute("aria-checked", String(names[index] === name));
      element.tabIndex = names[index] === name ? 0 : -1;
    });
  };
  const choose = (name: Name) => {
    if (name === chosen) return;
    show(name);
    act(name);
  };
  const element = el("div", "segments", ...buttons);
  element.setAttribute("role", "radiogroup");
  element.setAttribute("aria-label", label);
  element.addEventListener("keydown", (event) => {
    const step = { ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1 }[event.key];
    if (!step) return;
    event.preventDefault();
    const next = (names.indexOf(chosen) + step + names.length) % names.length;
    choose(names[next]!);
    buttons[next]!.focus();
  });
  show(chosen);
  return { element, show };
}

/** One setting: its name, what it does, and the control on the right. `place` is what the control is a part of. */
export function row(control: HTMLElement, name: string, help: string, place = control): HTMLElement {
  const label = el("label", "", name);
  label.htmlFor = control.id;
  const about = el("p", "", help);
  about.id = `${control.id}-help`;
  about.hidden = help === "";
  if (help) control.setAttribute("aria-describedby", about.id);
  return el("div", "setting", el("div", "", label, about), place);
}

/** A row that is a button as a whole, and leads to something. */
export function link(id: string, name: string, help: string, act: () => void, mark: IconName = "right"): HTMLButtonElement {
  const element = button("", "setting", act);
  element.id = id;
  const about = el("small", "", help);
  about.hidden = help === "";
  element.append(el("span", "", el("b", "", name), about), icon(mark));
  return element;
}

/** One of many things, in a single line: a picture, the name, what else there is to know, and what can be done. */
export function item(mark: Element, name: string, detail: string, ...end: HTMLElement[]): HTMLElement {
  const about = el("span", "detail", detail);
  about.hidden = detail === "";
  return el("div", "setting item", mark, el("div", "", el("b", "", name), about), ...end);
}

/** An icon that says something by itself. */
export function sign(name: IconName, className: string, label: string): HTMLElement {
  const element = el("span", `sign ${className}`, icon(name));
  element.setAttribute("role", "img");
  element.setAttribute("aria-label", label);
  hint(element, label);
  return element;
}

/** A button that is only an icon. */
export function tool(name: IconName, label: string, act: () => void, help = label): HTMLButtonElement {
  const element = button("", "square", act);
  element.append(icon(name));
  element.setAttribute("aria-label", label);
  hint(element, help);
  return element;
}

/**
 * A trash can, which asks once more in its own place. In a row, it is only seen while the mouse
 * or the keyboard is there. `verb` is what it does, and `help` what that means.
 */
export function remover(verb: string, name: string, help: string, act: () => void): [HTMLElement, HTMLButtonElement] {
  const box = el("span", "remover");
  const open = tool("trash", `${verb}: ${name}`, () => ask(), help);
  open.classList.add("remove");
  // What is safe is where the mouse already is, so a double click does not remove anything.
  const no = button(text.cancel, "small", () => close(true));
  const yes = button(verb, "small danger", () => {
    close(true);
    act();
  });
  const question = el("span", "sure", el("span", "", text.sure), yes, no);
  question.setAttribute("role", "group");
  question.setAttribute("aria-label", `${verb}: ${name}`);
  const ask = () => {
    box.replaceChildren(question);
    no.focus();
  };
  const close = (isFocused: boolean) => {
    box.replaceChildren(open);
    if (isFocused) open.focus();
  };
  // Not every system gives a button the focus with a click, and without it the question goes away.
  keepFocus(box);
  box.addEventListener("focusout", ({ relatedTarget }) => {
    if (question.isConnected && !(relatedTarget instanceof Node && question.contains(relatedTarget))) close(false);
  });
  box.addEventListener("keydown", (event) => {
    if (!question.isConnected) return;
    if (event.key === "Escape") close(true);
    else if (event.key === "ArrowLeft") yes.focus();
    else if (event.key === "ArrowRight") no.focus();
    else return;
    // Not the window or the list around it.
    event.preventDefault();
    event.stopPropagation();
  });
  box.append(open);
  return [box, open];
}

/** After something was removed, the keyboard goes on with what took its place. */
export function goOn(box: HTMLElement, index: number): void {
  const others = box.querySelectorAll<HTMLElement>(".remove");
  others[Math.min(index, others.length - 1)]?.focus();
}

/** A row without anything to press. */
export function fact(name: string, help: string, ...values: (Node | string)[]): HTMLElement {
  const about = el("p", "", help);
  about.hidden = help === "";
  return el("div", "setting", el("div", "", el("b", "", name), about), el("div", "value", ...values));
}

/** Several short facts next to each other. */
export function tiles(values: [name: string, value: string][]): HTMLElement {
  const drawn = values.map(([name, value]) => el("div", "", el("dt", "", name), el("dd", "", value)));
  return el("div", "setting", el("dl", "tiles", ...drawn));
}

export function toggle(id: string, isOn: boolean, act: (isOn: boolean) => void): HTMLInputElement {
  const input = el("input");
  input.id = id;
  input.type = "checkbox";
  input.setAttribute("role", "switch");
  input.checked = isOn;
  input.addEventListener("change", () => act(input.checked));
  return input;
}

/** Chooses a percentage. `show` is for while it moves, and `act` for when the user has decided. */
export function slider(id: string, value: number, show: (value: number) => void, act: (value: number) => void): [HTMLElement, HTMLInputElement] {
  const input = el("input");
  input.id = id;
  input.type = "range";
  [input.min, input.max, input.step] = ["10", "100", "10"];
  input.value = String(value);
  const output = el("output");
  const draw = () => {
    output.textContent = `${input.value}%`;
    input.setAttribute("aria-valuetext", output.textContent);
    input.style.setProperty("--part", `${((input.valueAsNumber - 10) / 90) * 100}%`);
  };
  draw();
  input.addEventListener("input", () => {
    draw();
    show(input.valueAsNumber);
  });
  input.addEventListener("change", () => act(input.valueAsNumber));
  return [el("span", "slider", input, output), input];
}

export function choice<Name extends string>(
  id: string,
  options: Record<Name, string>,
  chosen: Name,
  act: (name: Name) => void,
): Select {
  const select = new Select(id, (name) => act(name as Name));
  select.options = Object.entries<string>(options).map(([value, label]) => ({ value, label }));
  select.value = chosen;
  return select;
}
