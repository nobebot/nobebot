import { invoke } from "@tauri-apps/api/core";
import type { Preferences, Profile, Settings } from "./view";

/** Those of the current profile. Another profile loads the page again. */
export const settings = await invoke<Settings>("settings");

/** The user has chosen something else. */
export function prefer<Name extends keyof Preferences>(name: Name, value: Preferences[Name]): Promise<void> {
  Object.assign(settings, { [name]: value });
  return invoke("set_preference", { preference: { name, value } });
}

const SIZES: Record<Settings["text_size"], number> = { small: 0.9, normal: 1, large: 1.1, huge: 1.25 };

/** All sizes of texts in the style sheet follow `--type`. */
export function showTextSize(): void {
  document.documentElement.style.setProperty("--type", String(SIZES[settings.text_size]));
  // Some things have been measured with the old size.
  window.dispatchEvent(new Event("resize"));
}

const wantsRest = window.matchMedia("(prefers-reduced-motion: reduce)");

/** Whether the system asks for it, whatever the user has set here. */
export function isSystemCalm(): boolean {
  return wantsRest.matches;
}

/** Whether everything stays where it is. The bots still show with their eyes what they do. */
export function isCalm(): boolean {
  return settings.less_motion || wantsRest.matches;
}

/** Comes to the window when `isCalm` may have changed. */
export const MOTION = "motion";

/** The style sheets follow this class. */
export function showMotion(): void {
  document.documentElement.classList.toggle("calm", isCalm());
  window.dispatchEvent(new Event(MOTION));
}

wantsRest.addEventListener("change", showMotion);

/** Says after the page has loaded again that the settings were open, and where. */
const OPEN = "settings-open";

/** Has to be called before the page loads again because of something in the settings. */
export function comeBack(page: string): void {
  sessionStorage.setItem(OPEN, page);
}

/** Where the user was in the settings, if they were open. */
export function takePlace(): string | null {
  const page = sessionStorage.getItem(OPEN);
  sessionStorage.removeItem(OPEN);
  return page;
}

/** What the page itself remembers. */
const NAMES = ["left-pinned", "side-folded", "kept-approvals", "drafts", "place", "view", "scope", "draft-files", "changes-part"] as const;
type Name = (typeof NAMES)[number];

/** Versions without profiles have used the names alone, and the first profile goes on with them. */
function keyOf(name: Name, { id, is_first }: Pick<Profile, "id" | "is_first">): string {
  return is_first ? name : `${id}/${name}`;
}

/** Every profile has its own. `sessionStorage` only lasts until the app ends. */
export function recall(name: Name, storage: Storage = localStorage): string | null {
  return storage.getItem(keyOf(name, settings.profile));
}

export function remember(name: Name, value: string, storage: Storage = localStorage): void {
  storage.setItem(keyOf(name, settings.profile), value);
}

/** The user has removed the profile. */
export function forgetProfile(profile: Profile): void {
  for (const name of NAMES) {
    for (const storage of [localStorage, sessionStorage]) storage.removeItem(keyOf(name, profile));
  }
}
