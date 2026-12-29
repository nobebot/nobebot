import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { button, el, find } from "./dom";
import { setUpProfile } from "./profile";
import { setUpSettings, showSettings } from "./settings";
import { text } from "./text";
import { setUpUpdates } from "./update";

/** The buttons on the far left, and quitting the app. */
export async function setUpTools(): Promise<void> {
  setUpSettings();
  setUpProfile(() => showSettings("profile"));
  document.addEventListener("keydown", (event) => {
    if (!event.ctrlKey || event.shiftKey || event.altKey || event.key.toLowerCase() !== "q") return;
    event.preventDefault();
    if (!event.repeat) void invoke("quit_app");
  });

  await setUpConfirmation();
  await setUpUpdates();
}

/** The app asks before it interrupts the agent. */
async function setUpConfirmation(): Promise<void> {
  const dialog = find("confirm-quit", HTMLDialogElement);
  const title = el("h2", "", text.confirmQuit.title);
  title.id = "confirm-quit-title";
  dialog.append(
    title,
    el("p", "", text.confirmQuit.body),
    el(
      "div",
      "buttons",
      button(text.confirmQuit.stay, "primary", () => dialog.close()),
      // The second request is the confirmation.
      button(text.confirmQuit.quit, "", () => void invoke("quit_app")),
    ),
  );
  // Also when it was closed with the Escape key.
  dialog.addEventListener("close", () => void invoke("keep_running"));
  await listen("confirm-quit", () => {
    if (!dialog.open) dialog.showModal();
  });
}
