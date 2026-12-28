import { invoke } from "@tauri-apps/api/core";
import { tell } from "./cast";
import { button, el, find } from "./dom";
import { icon } from "./icons";
import { text } from "./text";
import type { TrustQuestion, Update } from "./view";
import { stayDuring } from "./views";

const dialog = find("trust-dialog", HTMLDialogElement);
let tab: number | undefined;

export function followTrust(update: Update): void {
  if (update.tab !== tab) dialog.close();
  tab = update.tab;
}

/**
 * Lets the shown team work in a folder. Asks first whether the user trusts it, if
 * they have not said so. Answers whether the team works there now, and fails with
 * a `FolderProblem`.
 */
export async function workIn(path: string): Promise<boolean> {
  const question = await stayDuring(tell<TrustQuestion | null>("choose_folder", { path }));
  if (!question) return true;
  if (!(await ask(question))) return false;
  await stayDuring(tell("trust_folder", { question: question.id }));
  return true;
}

/** The same for a folder where nobody goes yet. Answers whether the user trusts it. */
export async function agreeOn(path: string): Promise<boolean> {
  const question = await invoke<TrustQuestion | null>("ask_about_folder", { path });
  if (!question) return true;
  if (!(await ask(question))) return false;
  await invoke("agree_to_folder", { question: question.id });
  return true;
}

function ask({ path, real, git, programs, git_programs, trusted }: TrustQuestion): Promise<boolean> {
  const title = el("h2", "", icon("warning"), trusted ? text.trust.newTitle : text.trust.title);
  title.id = "trust-title";
  const body: Node[] = [el("pre", "target path", path)];
  if (real) body.push(el("p", "", text.trust.leadsTo), el("pre", "target path", real));
  if (!trusted) {
    const abilities = text.trust.abilities.map((ability) => el("li", "", ability));
    body.push(el("p", "", text.trust.body), el("ul", "", ...abilities));
  }
  if (!git) body.push(el("h3", "", text.trust.noGitTitle), el("p", "", text.trust.noGitBody));
  if (programs.length > 0) {
    if (!trusted) body.push(el("h3", "", text.trust.programsTitle));
    body.push(el("p", "", text.trust.programsBody), el("pre", "target", programs.join("\n")));
  }
  if (git_programs.length > 0) {
    body.push(el("h3", "", text.trust.gitTitle), el("p", "", text.trust.gitBody));
    body.push(el("pre", "target", git_programs.join("\n")));
  }
  body.push(el("p", "", text.trust.advice));

  return new Promise((resolve) => {
    let isAgreed = false;
    const stay = button(text.cancel, "primary", () => dialog.close());
    const agree = button(text.trust.agree, "", () => {
      isAgreed = true;
      dialog.close();
    });
    const sheet = el("div", "sheet", title, ...body);
    dialog.replaceChildren(sheet, el("div", "buttons", stay, agree));
    dialog.addEventListener("close", () => resolve(isAgreed), { once: true });
    if (!dialog.open) dialog.showModal();
    sheet.scrollTop = 0;
    stay.focus();
  });
}
