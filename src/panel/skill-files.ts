import { button, el } from "./dom";
import { hint } from "./hint";
import { icon } from "./icons";
import { sortFiles } from "./library";
import { language, text } from "./text";
import type { SkillFile, SkillFlaw, SkillProblem, SkillText } from "./view";

/** What went wrong, in words. */
export function problemText(problem: unknown): string {
  const { problem: code, flaw } = (problem ?? {}) as Partial<Extract<SkillProblem, { problem: "flawed" }>>;
  if (code === "flawed" && flaw) return flawText(flaw);
  return text.skills.problems[code as keyof typeof text.skills.problems] ?? text.skills.problems.failed;
}

export function flawText(flaw: SkillFlaw): string {
  return text.skills.flaws[flaw.code]("file" in flaw ? flaw.file : "");
}

export function sizeOf(bytes: number): string {
  const [value, unit] = bytes < 1000 ? [bytes, "byte"] : bytes < 1_000_000 ? [bytes / 1000, "kilobyte"] : [bytes / 1_000_000, "megabyte"];
  const locale = { polish: "pl", english: "en" }[language];
  return new Intl.NumberFormat(locale, { style: "unit", unit, maximumFractionDigits: value < 10 ? 1 : 0 }).format(value);
}

/** Somebody could run it, so nobody should miss it. */
export function scriptTag(): HTMLElement {
  const tag = el("span", "script-tag", icon("run"), text.skills.script);
  hint(tag, text.skills.scriptHelp);
  return tag;
}

/**
 * All files of a skill. Every one opens in its place, as plain text, so that nothing in it looks like
 * something else. `edit` is only there for files that the user may change.
 */
export function drawSkillFiles(files: SkillFile[], load: (path: string) => Promise<SkillText>, edit?: (path: string) => void, open = "SKILL.md"): HTMLElement {
  return el("ul", "skill-files", ...sortFiles(files).map((file) => drawFile(file, load, edit, file.path === open)));
}

function drawFile(file: SkillFile, load: (path: string) => Promise<SkillText>, edit: ((path: string) => void) | undefined, isOpen: boolean): HTMLElement {
  const { path, kind, size } = file;
  const end = path.lastIndexOf("/");
  const label = el("span", "path", el("b", "", path.slice(end + 1)));
  if (end > 0) label.append(el("span", "", path.slice(0, end)));
  const row = button("", "file", () => toggle(!content.isConnected));
  row.append(icon("right"), label, el("span", "lines", ...(kind === "script" ? [scriptTag()] : []), sizeOf(size)));
  const content = el("div", "diff");
  content.tabIndex = 0;
  content.setAttribute("aria-label", path);
  const tools = el("div", "file-tools");
  if (edit && kind !== "binary") {
    const change = button("", "small", () => edit(path));
    change.append(icon("edit"), text.skills.edit);
    tools.append(change);
  }
  const element = el("li", "", row);
  const toggle = (isOpen: boolean) => {
    row.setAttribute("aria-expanded", String(isOpen));
    if (!isOpen) {
      content.remove();
      tools.remove();
      return;
    }
    element.append(content, ...(tools.hasChildNodes() ? [tools] : []));
    if (!content.hasChildNodes()) void show();
  };
  const show = async () => {
    content.replaceChildren(el("p", "quiet", text.skills.loading));
    try {
      const { text: words, is_cut } = await load(path);
      const parts = words === null ? [el("p", "quiet", text.skills.binary)] : words === "" ? [el("p", "quiet", text.skills.emptyFile)] : [el("pre", "", words)];
      content.replaceChildren(...parts, ...(is_cut ? [el("p", "quiet", text.skills.cut)] : []));
    } catch (problem) {
      content.replaceChildren(el("p", "quiet", problemText(problem)));
    }
  };
  toggle(isOpen);
  return element;
}
