import { invoke } from "@tauri-apps/api/core";
import { botOf, bots, nameOf, tell } from "./cast";
import { button, el, find, keepFocus } from "./dom";
import { hint } from "./hint";
import { icon } from "./icons";
import { recall, remember } from "./own";
import { pickFiles } from "./picker";
import { showPreview } from "./preview";
import { language, text } from "./text";
import { thumbnail } from "./thumbnail";
import type { Added, Attachment, Bot, Refused, Support, Takes, Update } from "./view";

/** Those that every engine knows. */
const PICTURES = ["image/png", "image/jpeg", "image/gif", "image/webp"];

const box = find("files", HTMLElement);
const attach = find("attach", HTMLButtonElement);
const list = el("ul");
list.setAttribute("aria-label", text.files.list);
const problem = el("p", "problem");
problem.setAttribute("role", "alert");
/** Who sees the files. */
const about = el("p", "quiet");
box.append(list, problem, about);

/** What waits next to every message that the user has begun. */
const drafts = new Map<string, Attachment[]>(JSON.parse(recall("draft-files", sessionStorage) ?? "[]"));
/** What the models can read, as far as the app has asked. */
const known = new Map<string, Takes | "asking" | "unknown">();
let place = "";
let folder: string | null = null;
/** Nothing may start there before the user trusts it, not even to ask. */
let isReady = false;
let reader: Bot | undefined;
let isWholeTeam = false;
let drawn = "";
let changed = (): void => {};

/** Calls it whenever something else can be sent. */
export function setUpAttachments(onChange: () => void): void {
  changed = onChange;
  attach.append(icon("plus"));
  attach.setAttribute("aria-label", text.files.add);
  hint(attach, text.files.addHelp);
  keepFocus(attach);
  attach.addEventListener("click", () => void choose());
  window.addEventListener("pagehide", () => {
    const kept = [...drafts].filter(([, files]) => files.length > 0);
    remember("draft-files", JSON.stringify(kept), sessionStorage);
  });
}

/** Knows which conversation this is about, and who gets a message there. */
export function showAttachments(update: Update, now: string): void {
  if (now !== place) problem.textContent = "";
  place = now;
  folder = update.folder?.path ?? null;
  isReady = update.folder?.ready ?? false;
  isWholeTeam = update.talk === null;
  reader = update.talk === null ? bots().find(({ role }) => role === "boss") : botOf(update.talk);
  draw();
}

export function attachedPaths(): string[] {
  return files().map(({ path }) => path);
}

/** Why the message cannot go with these files. */
export function fileObstacle(): string {
  const states = files().map((file) => stateOf(file));
  return states.find(({ support }) => support === "no")?.why ?? states.find(({ support }) => support === "asking")?.why ?? "";
}

/** The message is on its way, and the files with it. */
export function forgetAttachments(of = place): void {
  drafts.delete(of);
  if (of === place) problem.textContent = "";
  draw();
}

/** One of them has changed since the user has chosen it. Nothing was sent. */
export function complainAbout({ path, problem: what }: Refused): void {
  problem.textContent = `${path.split(/[\\/]/).at(-1)}: ${text.files.problems[what]}`;
  draw();
}

function files(): Attachment[] {
  return drafts.get(place) ?? [];
}

async function choose(): Promise<void> {
  // The user may look at another conversation by then.
  const of = place;
  const paths = await pickFiles(folder);
  if (paths.length === 0) return;
  const added = await invoke<Added[]>("attach", { paths });
  const all = drafts.get(of) ?? [];
  const fresh = added.flatMap(({ file }) => (file && !all.some(({ path }) => path === file.path) ? [file] : []));
  drafts.set(of, [...all, ...fresh]);
  const refused = added.flatMap(({ path, problem }) => (problem ? [{ path, problem }] : []));
  if (of !== place) return;
  problem.textContent = "";
  if (refused[0]) complainAbout(refused[0]);
  draw();
}

function remove(file: Attachment): void {
  drafts.set(place, files().filter((other) => other !== file));
  problem.textContent = "";
  draw();
  find("message", HTMLTextAreaElement).focus();
}

/** Whether the bot can read it, and what to say about that. */
function stateOf({ kind, mime }: Attachment): { support: Support | "asking"; why: string } {
  if (kind === "text") return { support: "yes", why: "" };
  if (kind === "other") return { support: "no", why: text.files.unreadable };
  if (kind === "image" && !PICTURES.includes(mime)) return { support: "no", why: text.files.otherPicture };
  const takes = ask();
  if (takes === "asking") return { support: "asking", why: text.files.asking };
  const support = takes === "unknown" ? "unknown" : takes[kind];
  const who = reader?.model ?? (reader ? text.engines[reader.engine] : "");
  const what = text.files.kinds[kind];
  if (support === "no") return { support, why: text.files.refuses(who, what) };
  return { support, why: support === "unknown" ? text.files.perhaps(who) : "" };
}

/** Only once for every model. */
function ask(): Takes | "asking" | "unknown" {
  if (!reader) return "unknown";
  const key = JSON.stringify([folder, isReady, reader.engine, reader.model]);
  const answer = known.get(key);
  if (answer) return answer;
  known.set(key, "asking");
  void tell<Takes>("takes", { talk: isWholeTeam ? null : reader.id })
    .catch(() => "unknown" as const)
    .then((takes) => {
      known.set(key, takes);
      draw();
    });
  return "asking";
}

function draw(): void {
  const all = files();
  const states = all.map((file) => stateOf(file));
  // Not every time, because the user may be pressing something.
  const now = JSON.stringify([place, all, states, problem.textContent, reader?.id, isWholeTeam]);
  if (now !== drawn) {
    drawn = now;
    const rows = all.map((file, index) => {
      const { support, why } = states[index]!;
      const chip = drawAttachment(file, why);
      chip.classList.add(support);
      const drop = button("", "square", () => remove(file));
      drop.append(icon("close"));
      drop.setAttribute("aria-label", text.files.remove(file.name));
      hint(drop, text.files.remove(file.name));
      chip.append(drop);
      return el("li", "", chip);
    });
    list.replaceChildren(...rows);
    list.hidden = all.length === 0;
    about.textContent = all.length > 0 && isWholeTeam && reader && bots().length > 1 ? text.files.onlyFor(nameOf(reader)) : "";
    box.hidden = all.length === 0 && !problem.textContent;
  }
  changed();
}

/** A file next to a message, with what the user should know about it. */
export function drawAttachment(file: Attachment, note = ""): HTMLElement {
  const show = button("", "about-file", () => showPreview(file.path));
  const label = el("span", "", el("b", "", file.name), el("small", "", note || sizeOf(file.size)));
  show.append(thumbnail(file), label);
  hint(show, note ? `${file.path}\n${note}` : file.path);
  return el("span", "attachment", show);
}

/** For example 1,2 MB. */
export function sizeOf(bytes: number): string {
  const units = ["B", "kB", "MB", "GB"];
  const step = bytes < 1000 ? 0 : Math.min(Math.floor(Math.log10(bytes) / 3), units.length - 1);
  const locale = language === "polish" ? "pl" : "en";
  const number = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 }).format(bytes / 1000 ** step);
  return `${number} ${units[step]}`;
}
