import { COLORS, SHAPES, type BotColor, type BotShape, type Look } from "../../assets/shapes";
import { portrait, setColor } from "../figure";
import { el } from "./dom";
import { hint } from "./hint";
import { text } from "./text";

export const shapes = Object.keys(SHAPES) as BotShape[];
export const colors = Object.keys(COLORS) as BotColor[];

/** Lets the user choose a color and a shape. */
export class LookField {
  readonly element: HTMLElement;
  #colors: HTMLInputElement[];
  #shapes: HTMLInputElement[];
  /** The pictures show the chosen color. */
  #portraits = shapes.map(() => el("span"));

  /** `name` tells its radio buttons from those of others. */
  constructor(name: string, onChange: (look: Look) => void) {
    const [colorField, colorRadios] = radios(name, "color", text.bot.color, colors, text.colors, (value) => {
      const swatch = el("span", "swatch");
      setColor(swatch, { color: value });
      return swatch;
    });
    const portraitOf = (value: BotShape) => this.#portraits[shapes.indexOf(value)]!;
    const [shapeField, shapeRadios] = radios(name, "shape", text.bot.shape, shapes, text.shapes, portraitOf);
    this.#colors = colorRadios;
    this.#shapes = shapeRadios;
    this.element = el("div", "look", colorField, shapeField);
    for (const radio of [...colorRadios, ...shapeRadios]) {
      radio.addEventListener("change", () => {
        this.#draw();
        onChange(this.value);
      });
    }
  }

  get value(): Look {
    return {
      shape: shapes[this.#shapes.findIndex((radio) => radio.checked)] ?? "circle",
      color: colors[this.#colors.findIndex((radio) => radio.checked)] ?? "violet",
    };
  }

  /** Does not count as a choice of the user. */
  set value(look: Look) {
    this.#colors.forEach((radio, index) => (radio.checked = colors[index] === look.color));
    this.#shapes.forEach((radio, index) => (radio.checked = shapes[index] === look.shape));
    this.#draw();
  }

  #draw(): void {
    const { color } = this.value;
    shapes.forEach((shape, index) => this.#portraits[index]!.replaceChildren(portrait({ shape, color })));
  }
}

function radios<T extends string>(
  owner: string,
  name: string,
  label: string,
  values: readonly T[],
  names: Record<T, string>,
  draw: (value: T) => HTMLElement,
): [HTMLElement, HTMLInputElement[]] {
  const group = el("div", `choices ${name}`);
  group.setAttribute("role", "radiogroup");
  group.setAttribute("aria-label", label);
  const inputs = values.map((value) => {
    const radio = el("input");
    radio.type = "radio";
    radio.name = `${owner}-${name}`;
    radio.setAttribute("aria-label", names[value]);
    const choice = el("label", "choice", radio, draw(value));
    hint(choice, names[value]);
    group.append(choice);
    return radio;
  });
  return [group, inputs];
}
