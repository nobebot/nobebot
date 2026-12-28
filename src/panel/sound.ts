import { listen } from "@tauri-apps/api/event";

/** Two short notes, in hertz, and when they begin in seconds. */
const NOTES = [
  [660, 0],
  [880, 0.11],
] as const;
const LENGTH = 0.45;
const VOLUME = 0.12;

let last = -Infinity;

/** The app says when there is a notification with a sound, see src-tauri/src/news.rs. */
export async function setUpSound(): Promise<void> {
  await listen("chime", chime);
}

/** Made here, so that it sounds the same everywhere and needs no file. */
export function chime(): void {
  // Several bots may be done at the same time.
  if (performance.now() - last < 1000) return;
  last = performance.now();
  const context = new AudioContext();
  NOTES.forEach(([frequency, at], index) => {
    const start = context.currentTime + 0.05 + at;
    const volume = new GainNode(context, { gain: 0 });
    volume.gain.setValueAtTime(0, start);
    volume.gain.linearRampToValueAtTime(VOLUME, start + 0.012);
    volume.gain.exponentialRampToValueAtTime(0.0001, start + LENGTH);
    const note = new OscillatorNode(context, { frequency });
    note.connect(volume).connect(context.destination);
    note.start(start);
    note.stop(start + LENGTH);
    // Otherwise the sound card stays awake.
    if (index === NOTES.length - 1) note.addEventListener("ended", () => void context.close());
  });
}
