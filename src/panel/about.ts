import { invoke } from "@tauri-apps/api/core";
import logo from "../../assets/logo.svg";
import { button, el, find } from "./dom";
import { icon } from "./icons";
import { settings } from "./own";
import { fact, group, link } from "./rows";
import { text } from "./text";
import { updateGroup } from "./update";

const SYSTEMS: Partial<Record<string, string>> = { linux: "Linux", windows: "Windows", macos: "macOS" };
/** The texts that come with the app, see src-tauri/src/about.rs. */
type License = "nobebot" | "artwork" | "third_party";
const LICENSES: License[] = ["nobebot", "artwork", "third_party"];

const dialog = find("license", HTMLDialogElement);

/** What to say in a report about a problem, and whose work this is. */
export function aboutPage(): HTMLElement[] {
  const { system: [os, processor], webview } = settings;
  return [
    group(
      "",
      "",
      nameplate(),
      fact(text.about.system, "", `${SYSTEMS[os] ?? os} ${processor}`),
      ...(webview ? [fact("WebView", "", webview)] : []),
      link("open-repository", "GitHub", text.about.github, () => void invoke("open_repository"), "open"),
    ),
    updateGroup(),
    group(text.about.independent, "", el("div", "setting independence", ...text.about.independence.map((part) => el("p", "", part)))),
    group(
      text.about.licenses,
      "",
      ...LICENSES.map((license) => {
        const [name, help] = text.about.texts[license];
        return link(`license-${license}`, name, help, () => void showLicense(license, name));
      }),
    ),
  ];
}

function nameplate(): HTMLElement {
  const picture = el("img");
  picture.src = logo;
  picture.alt = "";
  return el("div", "setting nameplate", picture, el("b", "", "NobeBot"));
}

async function showLicense(license: License, name: string): Promise<void> {
  const title = el("h2", "", icon("info"), name);
  title.id = "license-title";
  const sheet = el("div", "sheet", el("p", "quiet", text.about.loading));
  // So that the keyboard can scroll it.
  sheet.tabIndex = 0;
  const close = button(text.about.close, "primary", () => dialog.close());
  dialog.replaceChildren(title, sheet, el("div", "buttons", close));
  dialog.showModal();
  close.focus();
  const content = await invoke<string | null>("license", { name: license });
  // Some are long, and only the parts in sight have to be laid out.
  const parts = content?.match(/(?:.*\n){1,200}|.+$/g) ?? [];
  sheet.replaceChildren(...parts.map((part) => el("pre", "", part)));
  if (parts.length === 0) sheet.replaceChildren(el("p", "problem", text.about.missing));
}

// They are big, so do not keep them.
dialog.addEventListener("close", () => dialog.replaceChildren());
