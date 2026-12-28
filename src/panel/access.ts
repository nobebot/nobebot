import { invoke } from "@tauri-apps/api/core";
import { button, el, find } from "./dom";
import { hint } from "./hint";
import { icon } from "./icons";
import { settings } from "./own";
import { Select } from "./select";
import { showSettings } from "./settings";
import { text } from "./text";
import type { Access, Folder, KnownFolder, Update } from "./view";

const dialog = find("confirm-unasked", HTMLDialogElement);
const badge = find("access", HTMLButtonElement);
const NAMES = Object.keys(text.access.names) as Access[];

export function setUpAccess(): void {
  badge.append(icon("read"), el("span", "", text.access.names.read_only));
  badge.addEventListener("click", () => showSettings("work"));
}

/** Nobody should wonder why the bots do nothing. Whether they ask is only said in the settings. */
export function showAccess({ folder }: Update): void {
  badge.hidden = folder?.access !== "read_only";
  const { because, readOnlyHelp } = text.access;
  hint(badge, folder?.because_of ? `${readOnlyHelp} ${because(text.access.names.read_only, folder.because_of)}` : readOnlyHelp);
}

/** These two hold whatever else is switched on. */
export function isBlock(access: Access): boolean {
  return access === "read_only" || access === "closed";
}

/** What holds because of another folder. Empty if this one decides for itself. */
export function limitOf({ limit }: KnownFolder): string {
  return limit ? text.access.because(text.access.names[limit.access], limit.folder) : "";
}

/**
 * Lets the user choose what the bots may do in a folder. Nothing if there is nothing to choose, because
 * the bots never ask anyway. Calls `done` afterwards, and `fail` if it did not work.
 */
export function accessOf(folder: KnownFolder, id: string, done: () => void, fail: () => void): Select | undefined {
  const { path, name, access } = folder;
  if (settings.never_ask && !isBlock(access)) return undefined;
  const select = new Select(id, async (chosen) => {
    const wanted = chosen as Access;
    if (wanted === "unasked" && !(await confirmUnasked(name))) {
      select.value = access;
      select.button.focus();
      return;
    }
    const isDone = await invoke<boolean>("set_access", { path, access: wanted }).catch(() => false);
    if (isDone) return done();
    select.value = access;
    fail();
  });
  // Without questions, there is no difference between the first one and the last one.
  const names = settings.never_ask ? NAMES.filter((name) => name !== "unasked") : NAMES;
  select.options = names.map((name) => ({ value: name, label: text.access.names[name] }));
  select.value = access;
  select.element.classList.add("access");
  select.element.dataset.access = access;
  select.button.setAttribute("aria-label", `${text.access.of(name)}: ${text.access.names[access]}`);
  return select;
}

/** Says what the bots could do then. For one folder, or for all of them. Closing it means no. */
export function confirmUnasked(folder?: string): Promise<boolean> {
  const { access } = text;
  const isAll = folder === undefined;
  const title = el("h2", "", icon("warning"), isAll ? access.everywhereTitle : access.folderTitle);
  title.id = "confirm-unasked-title";
  return new Promise((resolve) => {
    let isAgreed = false;
    const stay = button(text.cancel, "primary", () => dialog.close());
    const agree = button(access.turnOn, "danger", () => {
      isAgreed = true;
      dialog.close();
    });
    dialog.replaceChildren(
      title,
      ...(isAll ? [] : [el("pre", "target path", folder)]),
      el("p", "", isAll ? access.everywhereBody : access.folderBody),
      el("ul", "", ...access.risks.map((risk) => el("li", "", risk))),
      el("p", "", isAll ? access.everywhereEnd : access.folderEnd),
      el("div", "buttons", stay, agree),
    );
    dialog.addEventListener("close", () => resolve(isAgreed), { once: true });
    dialog.showModal();
    stay.focus();
  });
}

/** Instead of the conversation, in a folder where nobody may start. */
export function drawClosed({ because_of }: Folder, ...others: HTMLElement[]): HTMLElement {
  const { access } = text;
  return el(
    "div",
    "card warning",
    el("h2", "", icon("asks"), access.closedTitle),
    el("p", "", because_of ? access.closedBecause(because_of) : access.closed),
    el("div", "buttons", button(access.change, "primary", () => showSettings("work")), ...others),
  );
}
