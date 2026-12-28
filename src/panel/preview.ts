import { invoke } from "@tauri-apps/api/core";
import { sizeOf } from "./attachments";
import { tell } from "./cast";
import { button, el, find } from "./dom";
import { browseInside } from "./folders";
import { hint } from "./hint";
import { icon, type IconName } from "./icons";
import { commandLine } from "./install";
import { segments } from "./rows";
import { text } from "./text";
import type { Attachment, FileKind, FileProblem, Media, Shown, Update } from "./view";

const FILE_ICONS: Record<FileKind, IconName> = {
  text: "file",
  image: "picture",
  audio: "sound",
  video: "film",
  pdf: "file",
  other: "file",
};

export function iconOf({ kind, mime }: Attachment): IconName {
  return mime === SVG ? "picture" : FILE_ICONS[kind];
}

const dialog = find("preview", HTMLDialogElement);
const heading = el("h2");
heading.id = "preview-title";
const content = el("div", "viewer");
dialog.append(el("header", "", heading, button(text.changes.close, "", () => dialog.close())), content);

/** How long the system may need for the beginning of a sound or a video, in milliseconds. */
const PATIENCE = 6000;
/** Longer addresses are too much for WebKitGTK, in bytes of the file. */
const MAX_DATA = 40_000_000;
const isLinux = /linux/i.test(navigator.userAgent);
const SVG = "image/svg+xml";
/** How the user wants to see the pictures that are written as text. */
let side: "picture" | "code" = "picture";

let folder: string | null = null;
let tab = 0;
/** Ends what is played, and frees its memory. */
let clear = (): void => {};
/** Answers to older questions do not count any more. */
let request = 0;

dialog.addEventListener("close", stopPreview);

export function followPreview(update: Update): void {
  folder = update.folder?.path ?? null;
  if (update.tab !== tab && dialog.open) dialog.close();
  tab = update.tab;
}

/** Shows a file of the folder or of a message. */
export function showPreview(path: string): void {
  const name = path.split(/[\\/]/).at(-1)!;
  heading.replaceChildren(icon("file"), el("span", "", name));
  if (!dialog.open) dialog.showModal();
  void drawPreview(content, path, tab);
}

/** Lets the user look for a file in the folder, and shows it. */
export async function lookAround(): Promise<void> {
  if (!folder) return;
  const path = await browseInside(folder);
  if (path) showPreview(path);
}

/** Has to be called when the preview goes away. */
export function stopPreview(): void {
  request += 1;
  clear();
  clear = () => {};
}

/** Whether it can be seen as a picture, although it is text. */
export function isVector(path: string): boolean {
  return path.toLowerCase().endsWith(".svg");
}

/** The file as a picture for the page. Nothing in it can run there, and it cannot load anything. */
export function readPicture(file: Attachment, data: ArrayBuffer): Blob {
  return new Blob([data], { type: file.mime });
}

/**
 * Draws the file into `box`. There is only one preview at a time. `drawCode` shows the
 * text of a picture in another way than as it is.
 */
export async function drawPreview(box: HTMLElement, path: string, of: number, drawCode?: () => Promise<Node[]>): Promise<void> {
  stopPreview();
  const id = request;
  // A picture that is drawn anew stays until then.
  if (!isVector(path) || !box.querySelector(".sides")) box.replaceChildren(el("p", "quiet", text.preview.loading));
  const about = { tab: of, path };
  try {
    const { file, can_show, can_open } = await tell<Shown>("preview", about);
    if (id !== request) return;
    if (box === content) heading.firstElementChild!.replaceWith(icon(iconOf(file)));
    const shown = can_show ? await drawFile(file, about, () => id === request, drawCode) : drawNothing(file);
    if (id !== request) return;
    const problem = el("p", "problem");
    problem.setAttribute("role", "alert");
    const open = button("", "", () => {
      problem.textContent = "";
      tell("open_in_system", about).catch(() => (problem.textContent = text.preview.notOpened));
    });
    open.append(icon("open"), text.preview.open);
    const row = el("div", "preview-row", el("span", "quiet", sizeOf(file.size)));
    // The system would run some files, or nobody knows what they are.
    row.append(can_open ? open : el("span", "quiet", text.preview.notOpenable));
    box.replaceChildren(shown, problem, row);
  } catch (error) {
    if (id !== request) return;
    const why = text.files.problems[error as FileProblem] ?? text.files.problems.failed;
    box.replaceChildren(el("p", "quiet", text.preview.failed(why)));
  }
}

function drawNothing({ kind }: Attachment): HTMLElement {
  return el("p", "quiet", kind === "pdf" || kind === "other" ? text.preview.none : text.preview.tooBig);
}

async function drawFile(file: Attachment, about: { tab: number; path: string }, isWanted: () => boolean, drawCode?: () => Promise<Node[]>): Promise<HTMLElement> {
  const isMedia = file.kind === "audio" || file.kind === "video";
  const media = isMedia ? await invoke<Media>("media") : undefined;
  // Without it, the page would crash.
  if (media && !media.ready) return drawMissing(media);
  const data = await tell<ArrayBuffer>("read_preview", about);
  if (!isWanted()) return el("div");
  const code = () => {
    const element = el("pre", "", new TextDecoder().decode(data));
    element.tabIndex = 0;
    return element;
  };
  if (file.kind === "text" && file.mime !== SVG) return code();
  const blob = readPicture(file, data);
  if (media) return drawPlayer(file, blob, media);
  const address = URL.createObjectURL(blob);
  clear = () => URL.revokeObjectURL(address);
  const picture = await drawPicture(file, address);
  if (file.mime !== SVG) return picture;
  const box = el("div", "sides");
  const other = async () => [drawCode ? el("div", "diff", ...(await drawCode())) : code()];
  const show = async () => {
    const wanted = side;
    const nodes = wanted === "picture" ? [picture] : await other();
    if (wanted === side) box.replaceChildren(choice.element, ...nodes);
  };
  const choice = segments(text.preview.sides, { picture: text.preview.picture, code: text.preview.code }, side, (name) => {
    side = name;
    void show();
  });
  await show();
  return box;
}

async function drawPicture(file: Attachment, address: string): Promise<HTMLElement> {
  const picture = el("img", file.mime === SVG ? "vector" : "");
  picture.alt = file.name;
  picture.src = address;
  try {
    await picture.decode();
    return picture;
  } catch {
    return el("p", "quiet", text.preview.broken);
  }
}

/** What to do if the system cannot play it. */
function drawMissing({ command }: Media, why = text.preview.noCodec): HTMLElement {
  const box = el("div", "no-media", el("p", "", why));
  // Otherwise the codecs may well be there.
  if (command && why === text.preview.noCodec) box.append(el("p", "quiet", text.preview.codecHelp), commandLine(command));
  return box;
}

/** One way to give a file to the player. */
type Way = { isData: boolean; preload: "auto" | "metadata" };

/**
 * WebKitGTK is not reliable with a `blob:` address. With "metadata", it waits forever for
 * some files, and with "auto", it sometimes reads the wrong part of those over 2 MB. It is
 * reliable if the whole file is in the address, which cannot be too long. So there is more
 * than one way, and the next one follows if the beginning does not come.
 */
function waysFor(size: number): Way[] {
  const auto: Way = { isData: false, preload: "auto" };
  if (!isLinux) return [auto];
  const metadata: Way = { isData: false, preload: "metadata" };
  return size <= MAX_DATA ? [{ isData: true, preload: "auto" }, metadata] : [metadata, auto, auto];
}

function addressOf(content: Blob, { isData }: Way): Promise<string> {
  if (!isData) return Promise.resolve(URL.createObjectURL(content));
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.addEventListener("load", () => resolve(reader.result as string));
    reader.addEventListener("error", () => reject(new Error("The file could not be read")));
    reader.readAsDataURL(content);
  });
}

function drawPlayer(file: Attachment, content: Blob, codecs: Media): HTMLElement {
  const isVideo = file.kind === "video";
  const media = el(isVideo ? "video" : "audio");
  const box = el("div", `media waiting ${file.kind}`);
  const loading = el("p", "quiet", text.preview.loading);
  const ways = waysFor(content.size);
  let address = "";
  let timer = 0;
  let isOver = false;
  /** Whether the length is known, so that it can be played. */
  let isReady = false;
  const release = () => {
    clearTimeout(timer);
    media.pause();
    media.removeAttribute("src");
    // Stops what is still being read.
    media.load();
    URL.revokeObjectURL(address);
  };
  // An empty player would not say what is wrong.
  const giveUp = (why: string) => {
    isOver = true;
    release();
    box.classList.remove("waiting");
    box.replaceChildren(drawMissing(codecs, why));
  };
  const tryNext = async (why: string) => {
    release();
    const way = ways.shift();
    if (!way) return giveUp(why);
    const next = await addressOf(content, way).catch(() => "");
    if (!next) return void tryNext(why);
    if (isOver) return URL.revokeObjectURL(next);
    address = next;
    media.preload = way.preload;
    media.src = address;
    // Some errors never come.
    timer = setTimeout(() => void tryNext(text.preview.stuck), PATIENCE);
  };

  const play = button("", "square", () => toggle());
  const toggle = () => (media.paused ? void media.play().catch(refuse) : media.pause());
  // Stopping it again right away is no error.
  const refuse = (error: unknown) => {
    if (!(error instanceof DOMException && error.name === "AbortError")) giveUp(text.preview.stuck);
  };
  const draw = () => {
    const label = media.paused ? text.preview.play : text.preview.pause;
    play.replaceChildren(icon(media.paused ? "start" : "pause"));
    play.setAttribute("aria-label", label);
    hint(play, label);
  };

  const place = el("input");
  place.type = "range";
  [place.min, place.max, place.step, place.value] = ["0", "0", "0.1", "0"];
  place.setAttribute("aria-label", text.preview.place);
  const time = el("span", "time");
  const follow = () => {
    const length = Number.isFinite(media.duration) ? media.duration : 0;
    place.max = String(length);
    place.value = String(media.currentTime);
    place.style.setProperty("--part", `${length > 0 ? (media.currentTime / length) * 100 : 0}%`);
    time.textContent = `${clock(media.currentTime)} / ${clock(length)}`;
    place.setAttribute("aria-valuetext", time.textContent);
  };
  place.addEventListener("input", () => {
    media.currentTime = place.valueAsNumber;
    follow();
  });

  const mute = button("", "square", () => {
    media.muted = !media.muted;
    drawMute();
  });
  const drawMute = () => {
    const label = media.muted ? text.preview.unmute : text.preview.mute;
    mute.replaceChildren(icon(media.muted ? "muted" : "loud"));
    mute.setAttribute("aria-label", label);
    hint(mute, label);
  };

  for (const event of ["play", "pause", "ended"]) media.addEventListener(event, draw);
  for (const event of ["timeupdate", "loadedmetadata", "durationchange", "seeked"]) media.addEventListener(event, follow);
  media.addEventListener("error", () => {
    // Taking the address away is an error for some browsers.
    if (isOver || !media.hasAttribute("src")) return;
    if (isReady) giveUp(text.preview.stuck);
    else void tryNext(text.preview.noCodec);
  });
  media.addEventListener("loadedmetadata", () => {
    clearTimeout(timer);
    isReady = true;
    box.classList.remove("waiting");
    loading.remove();
    // Then only its sound can be played.
    if (media instanceof HTMLVideoElement && media.videoWidth === 0) media.replaceWith(drawMissing(codecs), media);
  });
  if (isVideo) media.addEventListener("click", toggle);
  draw();
  drawMute();
  follow();
  box.append(loading, media, el("div", "controls", play, place, time, mute));
  clear = () => {
    isOver = true;
    release();
  };
  void tryNext(text.preview.noCodec);
  return box;
}

/** For example 1:05. */
function clock(seconds: number): string {
  const whole = Math.floor(seconds);
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, "0")}`;
}
