import { invoke } from "@tauri-apps/api/core";
import { guard, leave, unsaved } from "./closing";
import { drawFile, drawLinesOf } from "./diff";
import { button, el, find, fit } from "./dom";
import { browseFolder } from "./folders";
import { icon, type IconName } from "./icons";
import { searchSkills, shortCommit } from "./library";
import { segments } from "./rows";
import { drawSkillFiles, flawText, problemText, scriptTag } from "./skill-files";
import { simplify, text } from "./text";
import type { Diff, FoundSkill, FoundSkills, Skill, SkillLicense, SkillReview, SkillSource, SkillText, SkillUpdate } from "./view";

export type Way = "own" | "folder" | "link";

/** Must match `MAX_NAME` in src-tauri/src/skills/format.rs. */
const MAX_NAME = 64;
/** Must match `MAX_DESCRIPTION` in src-tauri/src/skills/format.rs. */
const MAX_DESCRIPTION = 1024;
/** From here on, nobody finds something in a list just by looking. */
const MANY = 8;

const dialog = find("skill-dialog", HTMLDialogElement);
const title = el("h2");
title.id = "skill-title";
const sheet = el("div", "sheet");
const problem = el("p", "problem");
problem.setAttribute("role", "alert");
const go = el("button", "primary");
const back = button(text.skills.back, "", () => goBack());
const cancel = button(text.cancel, "end", () => leave(dialog));
const form = el("form", "", sheet, problem, el("div", "buttons", go, back, cancel));
form.addEventListener("submit", (event) => {
  event.preventDefault();
  if (!go.disabled) void act();
});
dialog.append(form);

let act: () => void | Promise<void> = () => {};
let goBack = (): void => {};
/** What the user would lose. */
let hasText = (): boolean => false;
/** Answers to older questions do not count any more. */
let request = 0;
let done: (skills: number[]) => void = () => {};

guard(dialog, () => unsaved(hasText()));
dialog.addEventListener("close", () => {
  request += 1;
  // It may still be downloading, and what it has got is not needed any more.
  void invoke("cancel_skills");
});

/** One step of the dialog. Without `next`, there is nothing to do but to close it. */
interface Page {
  mark: IconName;
  name: string;
  content: (Node | string)[];
  next?: [label: string, act: () => void | Promise<void>];
  back?: () => void;
  hasText?: () => boolean;
}

function show(page: Page): void {
  request += 1;
  title.replaceChildren(icon(page.mark), page.name);
  sheet.replaceChildren(title, ...page.content);
  problem.textContent = "";
  go.hidden = !page.next;
  go.disabled = false;
  go.textContent = page.next?.[0] ?? "";
  act = page.next?.[1] ?? (() => {});
  back.hidden = !page.back;
  goBack = page.back ?? (() => {});
  cancel.textContent = page.next ? text.cancel : text.skills.close;
  hasText = page.hasText ?? (() => false);
  if (!dialog.open) dialog.showModal();
  sheet.scrollTop = 0;
}

/** Waits for the app, and says what went wrong. Nothing comes back if the user has gone on in the meantime. */
async function wait<T>(work: Promise<T>): Promise<T | undefined> {
  const id = ++request;
  problem.textContent = "";
  const label = go.textContent;
  go.disabled = true;
  go.textContent = text.skills.working;
  try {
    const result = await work;
    return id === request ? result : undefined;
  } catch (error) {
    if (id === request) problem.textContent = problemText(error);
    return undefined;
  } finally {
    if (id === request) {
      go.disabled = false;
      go.textContent = label;
    }
  }
}

function field(label: string, input: HTMLInputElement | HTMLTextAreaElement, help = ""): HTMLElement {
  const name = el("label", "", label);
  name.htmlFor = input.id;
  const about = el("p", "about", help);
  about.id = `${input.id}-help`;
  if (help) input.setAttribute("aria-describedby", about.id);
  return el("div", "field", name, input, ...(help ? [about] : []));
}

function area(id: string, rows: number, example: string): HTMLTextAreaElement {
  const input = el("textarea");
  input.id = id;
  input.rows = rows;
  input.placeholder = example;
  input.addEventListener("input", () => fit(input));
  return input;
}

/** What the user has written stays, whichever way they look at. */
const ownName = el("input");
ownName.id = "skill-name";
ownName.maxLength = MAX_NAME;
ownName.placeholder = text.skills.own.nameExample;
const ownDescription = area("skill-description", 2, text.skills.own.descriptionExample);
ownDescription.maxLength = MAX_DESCRIPTION;
const ownText = area("skill-text", 8, text.skills.own.instructionsExample);
const link = el("input");
link.id = "skill-link";
link.placeholder = "https://github.com/…";
link.spellcheck = false;

/** Lets the user add skills. Afterwards, `act` gets the new ones. */
export function addSkills(way: Way, act: (skills: number[]) => void): void {
  done = act;
  for (const input of [ownName, ownDescription, ownText, link]) input.value = "";
  showWay(way);
}

function finish(skills: number[]): void {
  hasText = () => false;
  dialog.close();
  done(skills);
}

function showWay(way: Way): void {
  const ways = segments(text.skills.way, text.skills.ways, way, (next) => {
    showWay(next);
    // The buttons are new, and the keyboard stays where it was.
    sheet.querySelector<HTMLElement>('.segments [aria-checked="true"]')?.focus();
  });
  const own = [ownName, ownDescription, ownText];
  const pages: Record<Way, Pick<Page, "content" | "next">> = {
    own: {
      content: [
        field(text.skills.own.name, ownName),
        field(text.skills.own.description, ownDescription, text.skills.own.descriptionHelp),
        field(text.skills.own.instructions, ownText),
      ],
      next: [text.skills.own.create, createOwn],
    },
    folder: {
      content: [el("p", "about", text.skills.folderHelp)],
      next: [text.skills.chooseFolder, async () => {
        const path = await browseFolder(null);
        if (path !== undefined && dialog.open) await look({ folder: path }, way);
      }],
    },
    link: {
      content: [field(text.skills.link, link, text.skills.linkHelp)],
      next: [text.skills.look, () => look({ link: link.value }, way)],
    },
  };
  const page = pages[way];
  show({
    mark: "plus",
    name: text.skills.add,
    ...page,
    content: [ways.element, ...page.content],
    hasText: () => own.some(({ value }) => value.trim() !== ""),
  });
  for (const input of [ownDescription, ownText]) if (input.isConnected) fit(input);
  ({ own: ownName, folder: go, link })[way].focus();
}

async function createOwn(): Promise<void> {
  const [name, description, instructions] = [ownName, ownDescription, ownText].map(({ value }) => value.trim());
  const missing = !name ? ownName : !description ? ownDescription : !instructions ? ownText : undefined;
  if (missing) {
    problem.textContent = text.skills.own.missing;
    return missing.focus();
  }
  const id = await wait(invoke<number>("create_skill", { name, description, instructions }));
  if (id !== undefined) finish([id]);
}

async function look(place: { folder: string } | { link: string }, way: Way): Promise<void> {
  if ("link" in place && !place.link.trim()) return link.focus();
  const found = await wait(invoke<FoundSkills>("look_for_skills", { place }));
  if (!found) return;
  const usable = found.skills.filter((skill) => isFree(skill, found));
  // There is nothing to choose.
  if (found.skills.length === 1 && usable.length === 1) return review(found, [usable[0]!.path], () => showWay(way));
  choose(found, new Set(), way);
}

/** Whether the user can add it. */
function isFree(skill: FoundSkill, { known }: FoundSkills): boolean {
  return !skill.flaw && !known.includes(skill.path);
}

function choose(found: FoundSkills, chosen: Set<string>, way: Way): void {
  const list = el("div", "choices found");
  list.setAttribute("role", "group");
  list.setAttribute("aria-label", text.skills.found);
  const rows = found.skills.map((skill) => {
    const input = el("input");
    input.type = "checkbox";
    input.disabled = !isFree(skill, found);
    input.checked = chosen.has(skill.path);
    input.addEventListener("change", () => {
      if (input.checked) chosen.add(skill.path);
      else chosen.delete(skill.path);
      count();
    });
    const about = skill.flaw ? el("span", "flaw", flawText(skill.flaw)) : skill.description;
    const where = found.known.includes(skill.path) ? text.skills.known : skill.path;
    const element = el("label", "choice", input, el("span", "", el("b", "", skill.name || skill.path), about, el("small", "", where)));
    element.classList.toggle("off", input.disabled);
    return { skill, element };
  });
  const nothing = el("p", "quiet", text.skills.nothingFound);
  const search = el("input");
  search.setAttribute("aria-label", text.skills.search);
  search.placeholder = text.skills.search;
  const draw = () => {
    const shown = new Set(searchSkills(found.skills, search.value, simplify, ({ path }) => path));
    list.replaceChildren(...rows.filter(({ skill }) => shown.has(skill)).map(({ element }) => element));
    nothing.hidden = shown.size > 0;
  };
  search.addEventListener("input", draw);
  // Enter in the search would go on.
  search.addEventListener("keydown", (event) => event.key === "Enter" && event.preventDefault());
  const count = () => {
    go.disabled = chosen.size === 0;
    go.textContent = text.skills.next(chosen.size);
  };
  show({
    mark: "plus",
    name: text.skills.found,
    content: [
      drawSource(found.source),
      ...(found.skills.length > MANY ? [el("div", "search", icon("search"), search)] : []),
      list,
      nothing,
    ],
    next: ["", () => review(found, found.skills.map(({ path }) => path).filter((path) => chosen.has(path)), () => choose(found, chosen, way))],
    back: () => showWay(way),
  });
  draw();
  count();
  (found.skills.length > MANY ? search : list.querySelector<HTMLElement>("input:enabled") ?? back).focus();
}

/** Shows everything about the skills before the user agrees to them. */
async function review(found: FoundSkills, paths: string[], back: () => void): Promise<void> {
  const reviews = await wait(Promise.all(paths.map((path) => invoke<SkillReview>("review_skill", { draft: found.draft, path }))));
  if (!reviews) return;
  const parts = reviews.map((review, index) => {
    const path = paths[index]!;
    const skill = found.skills.find((skill) => skill.path === path)!;
    const load = (file: string): Promise<SkillText> =>
      file === "SKILL.md" ? Promise.resolve(review.text) : invoke<SkillText>("read_draft", { draft: found.draft, path, file });
    return el(
      "section",
      "review",
      el("h3", "", skill.name),
      el("p", "", skill.description),
      ...drawWarnings(review),
      drawFacts(found.source, path, review.license),
      drawSkillFiles(review.files, load),
      ...drawLicense(review.license),
    );
  });
  show({
    mark: "read",
    name: text.skills.review(paths.length),
    content: [el("p", "about", text.skills.reviewHelp), ...parts],
    next: [text.skills.install(paths.length), async () => {
      const skills = await wait(invoke<number[]>("install_skills", { draft: found.draft, paths }));
      if (skills) finish(skills);
    }],
    back,
  });
  // Not the button that agrees.
  sheet.tabIndex = -1;
  sheet.focus();
}

/** Scripts, and what the skill would like to be allowed. */
function drawWarnings({ files, ignored }: Pick<SkillReview, "files" | "ignored">): HTMLElement[] {
  const scripts = files.filter(({ kind }) => kind === "script").length;
  const others = files.filter(({ kind }) => kind === "binary").length;
  const note = (...content: (Node | string)[]) => el("p", "warn-note", icon("warning"), el("span", "", ...content));
  return [
    ...(scripts > 0 ? [note(text.skills.scripts(scripts))] : []),
    ...(others > 0 ? [note(text.skills.binaries(others))] : []),
    ...(ignored.length > 0 ? [note(text.skills.ignored(ignored.join(", ")))] : []),
  ];
}

function facts(...rows: [name: string, value: string | Node][]): HTMLElement {
  return el("dl", "facts", ...rows.flatMap(([name, value]) => [el("dt", "", name), el("dd", "", value)]));
}

/** Where a skill comes from. */
export function drawFacts(source: SkillSource, path: string, license: SkillLicense): HTMLElement {
  const rows: [string, string | Node][] = [];
  if (source.kind === "folder") rows.push([text.skills.facts.folder, path ? `${source.path}/${path}` : source.path]);
  if (source.kind === "github") {
    rows.push([text.skills.facts.repo, source.repo]);
    if (path) rows.push([text.skills.facts.path, path]);
    // A commit that the user has chosen is there anyway.
    if (source.reference && source.reference !== source.commit) rows.push([text.skills.facts.reference, source.reference]);
    rows.push([text.skills.facts.commit, el("code", "", source.commit)]);
  }
  if (source.kind !== "own") rows.push([text.skills.facts.license, licenseName(license)]);
  return facts(...rows);
}

function licenseName({ name, text: words }: SkillLicense): string {
  const first = words?.split("\n").find((line) => line.trim() !== "")?.trim();
  return name ?? (first ? first.slice(0, 100) : text.skills.noLicense);
}

/** The whole text, for whoever wants to read it. */
export function drawLicense({ text: words }: SkillLicense): HTMLElement[] {
  if (!words) return [];
  const content = el("div", "diff", el("pre", "", words));
  content.tabIndex = 0;
  content.hidden = true;
  const row = button("", "file", () => {
    content.hidden = !content.hidden;
    row.setAttribute("aria-expanded", String(!content.hidden));
  });
  row.setAttribute("aria-expanded", "false");
  row.append(icon("right"), el("span", "path", el("b", "", text.skills.licenseText)));
  return [el("div", "skill-files", row, content)];
}

function drawSource(source: SkillSource): HTMLElement {
  if (source.kind !== "github") return el("p", "about", source.kind === "folder" ? source.path : "");
  return el("p", "about", source.repo, " · ", ...(source.reference ? [source.reference, " · "] : []), el("code", "", shortCommit(source.commit)));
}

/** Looks for a newer version, and shows what is different before the user agrees to it. */
export async function updateSkill(skill: Skill, act: (skills: number[]) => void): Promise<void> {
  done = act;
  const isFolder = skill.source.kind === "folder";
  show({ mark: "again", name: text.skills.update, content: [el("p", "about", isFolder ? text.skills.lookingInFolder : text.skills.lookingOnGitHub)], next: ["", () => {}] });
  cancel.focus();
  const update = await wait(invoke<SkillUpdate>("look_for_update", { id: skill.id }));
  if (!update) {
    // There is nothing to try again here.
    if (problem.textContent) go.hidden = true;
    return;
  }
  const { draft, source, files, license, ignored } = update;
  if (draft === null) {
    show({ mark: "done", name: text.skills.update, content: [el("p", "about", text.skills.upToDate(skill.name))] });
    return cancel.focus();
  }
  const from = skill.source.kind === "github" ? skill.source.commit : "";
  const to = source.kind === "github" ? source.commit : "";
  const rows = files.map((file) => {
    const change = { path: file.path, kind: file.change, lines: file.kind === "binary" ? ("binary" as const) : { counted: { added: file.added, removed: file.removed } }, undo: false };
    const content = el("div", "diff");
    content.tabIndex = 0;
    content.hidden = true;
    const row = drawFile(change, () => {
      content.hidden = !content.hidden;
      row.setAttribute("aria-expanded", String(!content.hidden));
      if (content.hidden || content.hasChildNodes()) return;
      content.replaceChildren(el("p", "quiet", text.changes.loading));
      void drawLinesOf(change, () => invoke<Diff | null>("update_diff", { draft, file: file.path })).then((nodes) => content.replaceChildren(...nodes));
    });
    row.setAttribute("aria-expanded", "false");
    if (file.kind === "script") row.lastElementChild!.prepend(scriptTag());
    return el("li", "", row, content);
  });
  const news = files.filter(({ change }) => change !== "removed").map(({ path, kind }) => ({ path, kind, size: 0, hash: "" }));
  show({
    mark: "again",
    name: text.skills.updateOf(skill.name),
    content: [
      el("p", "about", text.skills.updateHelp),
      ...(skill.is_edited ? [el("p", "warn-note", icon("warning"), el("span", "", text.skills.losesEdits))] : []),
      ...drawWarnings({ files: news, ignored }),
      ...(update.is_license_new ? [el("p", "warn-note", icon("warning"), el("span", "", text.skills.newLicense))] : []),
      ...(from && to ? [facts([text.skills.facts.now, el("code", "", from)], [text.skills.facts.next, el("code", "", to)], [text.skills.facts.license, licenseName(license)])] : []),
      ...(rows.length > 0 ? [el("ul", "skill-files", ...rows)] : []),
      ...(update.is_license_new ? drawLicense(license) : []),
    ],
    next: [text.skills.updateNow, async () => {
      const result = await wait(invoke<null>("update_skill", { draft }));
      if (result !== undefined) finish([skill.id]);
    }],
  });
  sheet.tabIndex = -1;
  sheet.focus();
}

/** Lets the user change one file. */
export async function editSkill(skill: Skill, path: string, act: (skills: number[]) => void): Promise<void> {
  done = act;
  const input = area("skill-file", 18, "");
  input.className = "source";
  input.spellcheck = false;
  input.setAttribute("aria-label", path);
  let before: string;
  try {
    before = await invoke<string>("edit_skill", { id: skill.id, path });
  } catch (error) {
    show({ mark: "warning", name: path, content: [el("p", "about", problemText(error))] });
    return;
  }
  // The field has only one way to end a line.
  const ends = before.includes("\r\n") ? "\r\n" : "\n";
  input.value = before;
  const first = input.value;
  show({
    mark: "edit",
    name: path,
    content: [...(skill.source.kind === "own" ? [] : [el("p", "about", text.skills.editCopy)]), input],
    next: [text.save, async () => {
      if (input.value === first) return finish([skill.id]);
      const words = input.value.replaceAll("\n", ends);
      const result = await wait(invoke<null>("write_skill", { id: skill.id, path, text: words }));
      if (result !== undefined) finish([skill.id]);
    }],
    hasText: () => input.value !== first,
  });
  input.focus();
  input.setSelectionRange(0, 0);
  input.scrollTop = 0;
}
