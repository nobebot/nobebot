import { invoke } from "@tauri-apps/api/core";
import { browse, browseFiles, browseFolder } from "./folders";
import { settings } from "./own";
import { text } from "./text";
import { workIn } from "./trust";
import type { Wanted } from "./view";

/** The window of the system is open. A second one would only confuse. */
let isOpen = false;

/** Lets the user look for any folder for the shown team. Says what went wrong with it, if they do not see it there. */
export async function pickFolder(start: string | null, complain: (error: unknown) => void): Promise<void> {
  if (settings.picker === "app") return browse();
  const [path] = await ask("folders", text.chooseFolder, start);
  if (path) await workIn(path).catch(complain);
}

/** Lets the user look for a folder, but nobody goes there. Nothing if they change their mind. */
export async function pickPlace(start: string | null): Promise<string | undefined> {
  if (settings.picker === "app") return browseFolder(start);
  return (await ask("folders", text.chooseFolder, start))[0];
}

/** Nothing if the user changes their mind. */
export async function pickPicture(): Promise<string | undefined> {
  if (settings.picker === "app") return browseFiles("pictures", null);
  return (await ask("pictures", text.folders.picture, null))[0];
}

/** Begins in the folder of the team. */
export async function pickFiles(start: string | null): Promise<string[]> {
  if (settings.picker === "system") return ask("files", text.folders.file, start);
  const path = await browseFiles("files", start);
  return path ? [path] : [];
}

async function ask(kind: Wanted, title: string, start: string | null): Promise<string[]> {
  if (isOpen) return [];
  isOpen = true;
  try {
    return await invoke<string[]>("pick", { wish: { kind, title, start } });
  } finally {
    isOpen = false;
  }
}
