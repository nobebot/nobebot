import { lexer, type Token, type Tokens } from "marked";
import { el } from "./dom";
import { hint } from "./hint";

/**
 * Draws the Markdown of the agent.
 *
 * What the agent writes may come from any file or website that it has read, so
 * it never becomes HTML, and nothing in it is loaded or opened.
 */
export function markdown(source: string): DocumentFragment {
  return draw(lexer(source));
}

/** The beginning in one line, without any formatting. */
export function summary(source: string): string {
  const parts = lexer(source).filter(({ type }) => !["space", "def", "hr"].includes(type));
  // A title says less than what comes below it.
  const first = parts.find(({ type }) => type !== "heading") ?? parts[0];
  if (!first) return "";
  const list = first.type === "list" ? (first as Tokens.List).items[0]?.tokens : [first];
  const line = draw(list).textContent.trim().split("\n")[0]!;
  // Not after a number or an abbreviation, because those go on in small letters.
  return line.split(/(?<=[.!?…]) (?=\p{Lu})/u)[0]!;
}

function draw(tokens: Token[] | undefined): DocumentFragment {
  const fragment = document.createDocumentFragment();
  for (const token of tokens ?? []) fragment.append(drawToken(token as Tokens.Generic));
  return fragment;
}

function drawToken(token: Tokens.Generic): Node | string {
  switch (token.type) {
    case "space":
    case "def":
    case "checkbox":
      return "";
    case "br":
      return el("br");
    case "hr":
      return el("hr");
    case "paragraph":
      return el("p", "", draw(token.tokens));
    case "heading":
      return el(token.depth <= 2 ? "h2" : "h3", "", draw(token.tokens));
    case "blockquote":
      return el("blockquote", "", draw(token.tokens));
    case "strong":
      return el("strong", "", draw(token.tokens));
    case "em":
      return el("em", "", draw(token.tokens));
    case "del":
      return el("del", "", draw(token.tokens));
    case "codespan":
      return el("code", "", token.text);
    case "code":
      return el("pre", "", el("code", "", token.text));
    case "list":
      return drawList(token as Tokens.List);
    case "table":
      return drawTable(token as Tokens.Table);
    case "link":
      return drawLink(token as Tokens.Link);
    case "image":
      return token.text || token.href;
    case "text":
    case "escape":
      return token.tokens ? draw(token.tokens) : token.text;
    default:
      // HTML and anything unknown is shown the way it was written.
      return token.raw;
  }
}

function drawList(list: Tokens.List): HTMLElement {
  const element = el(list.ordered ? "ol" : "ul");
  if (element instanceof HTMLOListElement && list.start) element.start = list.start;
  for (const item of list.items) {
    const mark = item.task ? (item.checked ? "☑ " : "☐ ") : "";
    element.append(el("li", "", mark, draw(item.tokens)));
  }
  return element;
}

function drawTable(table: Tokens.Table): HTMLElement {
  const row = (tag: "th" | "td", cells: Tokens.TableCell[]) =>
    el("tr", "", ...cells.map((cell) => el(tag, "", draw(cell.tokens))));
  return el(
    "div",
    "table",
    el(
      "table",
      "",
      el("thead", "", row("th", table.header)),
      el("tbody", "", ...table.rows.map((cells) => row("td", cells))),
    ),
  );
}

/** Links are only text. The address is visible, so nobody has to guess it. */
function drawLink(link: Tokens.Link): Node {
  const label = el("span", "link", draw(link.tokens));
  // Antigravity links every file that it mentions, and its own conversations.
  if (/^(file|conversation):/.test(link.href)) {
    hint(label, link.href);
    return label;
  }
  if (label.textContent !== link.href) label.append(` (${link.href})`);
  return label;
}
