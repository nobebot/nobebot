import { invoke } from "@tauri-apps/api/core";
import { LARGE, SMALL } from "../../assets/shapes";
import { avatar, LiveAvatar, portrait } from "../figure";
import { el } from "./dom";
import type { Profile } from "./view";

/** How many pixels every side has. Must match `SIDE` in src-tauri/src/picture.rs. */
const SIDE = 192;

/** The pictures of the profiles. A new one starts anew. */
const known = new Map<string, Promise<ImageBitmap | undefined>>();

/** What stands for the profile: its picture, or a shape like those of the bots. */
export function face(profile: Profile, isBig = false): HTMLCanvasElement {
  const canvas = profile.has_picture ? photo(profile, isBig ? 64 : 32) : (isBig ? portrait : avatar)(profile);
  canvas.classList.add("face");
  canvas.classList.toggle("big", isBig);
  return canvas;
}

/** Like `face`, but a shape moves as a bot does that is free. Only for one place at a time. */
export class LiveFace {
  readonly #isBig: boolean;
  readonly #shape: LiveAvatar;

  constructor(isBig = false) {
    this.#isBig = isBig;
    this.#shape = isBig
      ? new LiveAvatar(LARGE, { canRest: true })
      : new LiveAvatar(SMALL, { canRest: true, isAside: true });
    this.#shape.element.classList.add("face");
    this.#shape.element.classList.toggle("big", isBig);
  }

  /** The same canvas every time, so a shape goes on with what it does. */
  show(profile: Profile): HTMLCanvasElement {
    if (profile.has_picture) return face(profile, this.#isBig);
    this.#shape.show(profile, "idle");
    return this.#shape.element;
  }
}

function photo({ id }: Profile, size: number): HTMLCanvasElement {
  const canvas = el("canvas", "photo");
  canvas.setAttribute("aria-hidden", "true");
  canvas.width = canvas.height = Math.round(size * window.devicePixelRatio);
  void load(id).then((picture) => {
    const context = canvas.getContext("2d");
    if (!picture || !context) return;
    context.imageSmoothingQuality = "high";
    context.drawImage(picture, 0, 0, canvas.width, canvas.height);
  });
  return canvas;
}

function load(id: string): Promise<ImageBitmap | undefined> {
  let picture = known.get(id);
  if (!picture) {
    picture = invoke<ArrayBuffer>("profile_picture", { id })
      .then((file) => (file.byteLength > 0 ? createImageBitmap(new Blob([file])) : undefined))
      .catch(() => undefined);
    known.set(id, picture);
  }
  return picture;
}

/**
 * Gives the current profile a picture from a file. Only the middle of it, small, and
 * drawn anew, so nothing else that is in the file gets any further.
 */
export async function usePicture(path: string, id: string): Promise<void> {
  const file = await invoke<ArrayBuffer>("read_picture", { path });
  const whole = await createImageBitmap(new Blob([file]));
  const part = Math.min(whole.width, whole.height);
  const canvas = el("canvas");
  canvas.width = canvas.height = SIDE;
  const context = canvas.getContext("2d")!;
  context.imageSmoothingQuality = "high";
  context.drawImage(whole, (whole.width - part) / 2, (whole.height - part) / 2, part, part, 0, 0, SIDE, SIDE);
  whole.close();
  const small = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, "image/png"));
  if (!small) throw new Error("The picture could not be written");
  await invoke("set_picture", new Uint8Array(await small.arrayBuffer()));
  known.delete(id);
}

export async function dropPicture(id: string): Promise<void> {
  await invoke("remove_picture");
  known.delete(id);
}
