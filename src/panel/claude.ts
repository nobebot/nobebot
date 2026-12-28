import { invoke } from "@tauri-apps/api/core";
import { button, el, find } from "./dom";
import { icon } from "./icons";
import { text } from "./text";

const dialog = find("confirm-claude", HTMLDialogElement);

/** What it means to use Claude Code here. True if the user agrees to that. */
export function confirmClaude(): Promise<boolean> {
  const title = el("h2", "", icon("warning"), text.claude.title);
  title.id = "confirm-claude-title";
  const body = el("p", "", text.claude.body);
  body.id = "confirm-claude-body";
  const risks = el("ul", "", ...text.claude.risks.map((risk) => el("li", "", risk)));
  risks.id = "confirm-claude-risks";
  const rules = button(text.claude.rules, "link", () => void invoke("open_claude_rules"));
  let hasAgreed = false;
  const stay = button(text.cancel, "primary", () => dialog.close());
  const agree = button(text.claude.agree, "danger", () => {
    hasAgreed = true;
    dialog.close();
  });
  dialog.replaceChildren(title, body, risks, rules, el("div", "buttons", stay, agree));
  dialog.showModal();
  stay.focus();
  return new Promise((resolve) => {
    dialog.addEventListener("close", () => resolve(hasAgreed), { once: true });
  });
}
