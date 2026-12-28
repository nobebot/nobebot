import { button, el } from "./dom";
import { hint } from "./hint";
import { icon } from "./icons";
import { text } from "./text";
import type { Change, Diff, DiffLine } from "./view";

export const icons = { added: "plus", changed: "edit", removed: "minus" } as const;
const signs = { same: " ", added: "+", removed: "−" } as const;

/** A list of files, where every one leads to what is different in it. */
export function drawFiles<T extends Change>(files: T[], act: (file: T) => void, note?: (file: T) => HTMLElement): HTMLElement {
  const rows = files.map((file) => {
    const row = drawFile(file, () => act(file));
    if (note) row.lastElementChild!.before(note(file));
    return el("li", "", row);
  });
  return el("ul", "", ...rows);
}

export function drawFile(file: Change, act: () => void): HTMLElement {
  const [folder, name] = split(file.path);
  const row = button("", `file ${file.kind}`, act);
  const kind = icon(icons[file.kind]);
  const label = el("span", "path", el("b", "", name));
  if (folder) label.append(el("span", "", folder));
  row.append(kind, label, describeLines(file));
  hint(row, `${file.path} (${text.changes.kinds[file.kind]})`);
  return row;
}

function split(path: string): [string, string] {
  const end = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return [path.slice(0, Math.max(end, 0)), path.slice(end + 1)];
}

export function describeLines({ lines }: Change): HTMLElement {
  return typeof lines === "string" ? el("span", "lines", text.changes.short[lines]) : drawLines(lines.counted);
}

/** How many lines are new, and how many are gone. */
export function drawLines({ added, removed }: { added: number; removed: number }): HTMLElement {
  const count = el("span", "lines");
  if (added > 0 || removed === 0) count.append(el("span", "added", `+${added}`));
  if (removed > 0) count.append(el("span", "removed", `−${removed}`));
  return count;
}

/** What is different in a file, or why nobody can tell. */
export async function drawLinesOf(file: Change, load: () => Promise<Diff | null>): Promise<Node[]> {
  if (typeof file.lines === "string") return [el("p", "quiet", text.changes.why[file.lines])];
  const diff = await load().catch(() => null);
  return diff ? drawDiff(diff) : [el("p", "quiet", text.changes.failed)];
}

function drawDiff({ hunks, is_cut }: Diff): Node[] {
  const nodes: Node[] = hunks.map((lines) => el("div", "hunk", ...lines.map(drawLine)));
  // For example an empty file, or only another way to end lines.
  if (nodes.length === 0) nodes.push(el("p", "quiet", text.changes.nothing));
  if (is_cut) nodes.push(el("p", "quiet", text.changes.cut));
  return nodes;
}

function drawLine({ kind, number, text: line }: DiffLine): HTMLElement {
  const sign = el("span", "sign", signs[kind]);
  return el("div", kind, el("span", "number", String(number)), sign, el("code", "", line));
}
