import { el } from "./dom";
import { icon } from "./icons";
import { iconOf, isVector, readPicture } from "./preview";
import { tell } from "./cast";
import type { Attachment } from "./view";

/** In pixels of the page. Must match `.thumbnail` in panel.css. */
const SIDE = 34;
/** So many are kept. The conversation is drawn anew all the time. */
const MAX_KNOWN = 60;

const known = new Map<string, Promise<ImageBitmap | HTMLImageElement | undefined>>();

/** A small picture of the file, or an icon if it is none or is gone. */
export function thumbnail(file: Attachment): Element {
  const sign = icon(iconOf(file));
  if (file.kind !== "image" && !isVector(file.path)) return sign;
  const place = el("span", "thumbnail", sign);
  void load(file).then((picture) => {
    if (!picture) return;
    const canvas = el("canvas");
    canvas.setAttribute("aria-hidden", "true");
    canvas.width = canvas.height = Math.round(SIDE * window.devicePixelRatio);
    const { width, height } = picture;
    // Photos fill it, and drawings are seen as a whole.
    const isWhole = isVector(file.path);
    const scale = (isWhole ? Math.min : Math.max)(canvas.width / width, canvas.height / height);
    const context = canvas.getContext("2d")!;
    context.imageSmoothingQuality = "high";
    const [x, y] = [(canvas.width - width * scale) / 2, (canvas.height - height * scale) / 2];
    context.drawImage(picture, x, y, width * scale, height * scale);
    place.classList.add("drawn");
    place.replaceChildren(canvas);
  });
  return place;
}

function load(file: Attachment): Promise<ImageBitmap | HTMLImageElement | undefined> {
  const key = JSON.stringify([file.path, file.size]);
  let picture = known.get(key);
  if (!picture) {
    picture = read(file).catch(() => undefined);
    // The one that was used the longest time ago goes first.
    if (known.size >= MAX_KNOWN) known.delete(known.keys().next().value!);
  } else known.delete(key);
  known.set(key, picture);
  return picture;
}

async function read(file: Attachment): Promise<ImageBitmap | HTMLImageElement> {
  const data = await tell<ArrayBuffer>("read_preview", { path: file.path });
  const address = URL.createObjectURL(readPicture(file, data));
  try {
    const picture = new Image();
    picture.src = address;
    await picture.decode();
    const { naturalWidth: width, naturalHeight: height } = picture;
    if (isVector(file.path)) {
      // Some only say how wide they are compared to their height, or nothing at all.
      [picture.width, picture.height] = width && height ? [width, height] : [SIDE, SIDE];
      return picture;
    }
    // Not all of a big photo has to stay in the memory.
    const scale = Math.min(1, (SIDE * 4) / Math.min(width, height));
    const size = { resizeWidth: Math.max(1, Math.round(width * scale)), resizeHeight: Math.max(1, Math.round(height * scale)) };
    return await createImageBitmap(picture, { ...size, resizeQuality: "high" });
  } finally {
    URL.revokeObjectURL(address);
  }
}
