import { invoke } from "@tauri-apps/api/core";
import { isAnybodyBusy } from "./cast";
import { button, el, find } from "./dom";
import { icon } from "./icons";
import { text } from "./text";

const dialog = find("confirm-history", HTMLDialogElement);

/** Asks whether to forget all conversations of the profile. `done` is called afterwards. */
export function askToClear(done: () => void): void {
  const title = el("h2", "", icon("warning"), text.history.title);
  title.id = "confirm-history-title";
  const problem = el("p", "problem");
  problem.setAttribute("role", "alert");
  const keep = button(text.cancel, "primary", () => dialog.close());
  const clear = button(text.history.clear, "danger", async () => {
    clear.disabled = true;
    const isDone = await invoke<boolean>("clear_history");
    clear.disabled = false;
    if (!isDone) {
      problem.textContent = text.history.busy;
      return;
    }
    dialog.close();
    done();
  });
  if (isAnybodyBusy()) problem.textContent = text.history.busy;
  dialog.replaceChildren(
    title,
    el("p", "", text.history.body),
    el("p", "", text.profile.forgets),
    el("p", "", text.tabs.keeps),
    problem,
    el("div", "buttons", keep, clear),
  );
  dialog.showModal();
  keep.focus();
}
