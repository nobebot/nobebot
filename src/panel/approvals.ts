import { tell } from "./cast";
import { button, el, find } from "./dom";
import { hint } from "./hint";
import { icon, type IconName } from "./icons";
import { recall, remember } from "./own";
import { goOn, item, remover } from "./rows";
import { text } from "./text";
import type { Approval, NoticeCode, Update } from "./view";

/** Which old permissions the user wants to keep, for every folder. */
const KEPT = "kept-approvals";

const dialog = find("approvals", HTMLDialogElement);
const own = el("div", "group");
const list = el("div", "group");
let view: Update | undefined;
let drawnOwn = "";
/** Where something was just removed, so that the keyboard goes on from there. */
let gap: { box: Element | null; index: number } | undefined;
/** Answers to older questions do not count any more. */
let request = 0;
/** What OpenCode allows in the folders that were looked at. */
const old = new Map<string, Approval[]>();

const title = el("h2", "", icon("key"), text.approvals.title);
title.id = "approvals-title";
dialog.append(
  title,
  el("p", "", text.approvals.ownHelp),
  own,
  el("h3", "", text.approvals.old),
  el("p", "", text.approvals.oldHelp),
  list,
  el("div", "buttons", button(text.approvals.close, "primary", () => dialog.close())),
);

/** `redraw` is called when there is something new for `drawOldApprovals`. */
export function updateApprovals(update: Update, redraw: () => void): void {
  view = update;
  if (dialog.open) drawOwn();
  const { folder, bots } = update;
  // OpenCode may only start where the user trusts the project.
  if (!folder?.ready || old.has(folder.path)) return;
  if (!bots.some(({ engine }) => engine === "opencode")) return;
  old.set(folder.path, []);
  void tell<Approval[]>("approvals").then(
    (approvals) => {
      old.set(folder.path, approvals);
      redraw();
    },
    // The dialog says why, and most people do not need to know.
    () => {},
  );
}

/** Shows what the user has allowed for good, and lets them take it back. */
export async function showApprovals(): Promise<void> {
  if (!dialog.open) dialog.showModal();
  drawOwn();
  if (!view?.folder) {
    list.replaceChildren(el("p", "setting quiet", text.approvals.noFolder));
    return;
  }
  list.replaceChildren(el("p", "setting quiet", text.approvals.loading));
  await refresh();
}

function drawOwn(): void {
  const allowed = view?.allowed ?? [];
  // Not every time, because the user may be deciding about one.
  const content = JSON.stringify(allowed);
  if (content === drawnOwn && own.childElementCount > 0) return;
  drawnOwn = content;
  const drawn = allowed.map(({ command, place, here }) => {
    // The end of a path says the most.
    const label = here ? "" : `…/${place.split(/[\\/]/).slice(-2).join("/")}`;
    const help = here ? text.approvals.here : `${text.place} ${place}`;
    return draw("run", label, help, command, () => tell("forget_command", { command, place }));
  });
  own.replaceChildren(...(drawn.length > 0 ? drawn : [el("p", "setting quiet", text.approvals.empty)]));
  closeGap(own);
}

async function refresh(): Promise<void> {
  const id = ++request;
  const path = view?.folder?.path;
  let content: Node[];
  try {
    const approvals = await tell<Approval[]>("approvals");
    if (path) old.set(path, approvals);
    content = approvals.map((approval) => {
      const remove = () => tell("remove_approval", { id: approval.id }).then(refresh);
      return draw("key", actionOf(approval), actionOf(approval), approval.resource, remove);
    });
    if (content.length === 0) content.push(el("p", "setting quiet", text.approvals.oldEmpty));
  } catch (error) {
    content = [problem(error)];
  }
  if (id !== request) return;
  list.replaceChildren(...content);
  closeGap(list);
}

function closeGap(box: HTMLElement): void {
  if (gap?.box !== box) return;
  goOn(box, gap.index);
  gap = undefined;
}

function actionOf({ action }: Approval): string {
  return text.approvals.actions[action] ?? action;
}

function draw(mark: IconName, label: string, help: string, content: string, take: () => Promise<unknown>): HTMLElement {
  const [remove, open] = remover(text.approvals.remove, content, text.approvals.removeHelp, () => {
    const box = line.parentElement;
    gap = { box, index: [...(box?.children ?? [])].indexOf(line) };
    open.disabled = true;
    // The list is drawn again, instead of trusting that it worked.
    take().catch((error: unknown) => {
      open.disabled = false;
      list.prepend(problem(error));
    });
  });
  const line = item(icon(mark), "", label, remove);
  // All of it can be read, however long it is.
  line.querySelector("b")!.replaceWith(el("code", "", content));
  hint(line.querySelector<HTMLElement>(".detail")!, help);
  return line;
}

/** Offers to take back what earlier versions have allowed much too widely. */
export function drawOldApprovals(redraw: () => void): Node[] {
  const path = view?.folder?.path;
  if (!path || !view?.folder?.ready) return [];
  const broad = (old.get(path) ?? []).filter((approval) => approval.broad);
  const names = JSON.stringify(broad.map(({ id }) => id).sort());
  if (broad.length === 0 || kept()[path] === names) return [];
  const failure = el("p", "problem");
  const revoke = button(text.approvals.revokeAll, "primary", () => {
    revoke.disabled = true;
    void revokeAll(path, broad).then(
      () => redraw(),
      (error: unknown) => {
        revoke.disabled = false;
        failure.replaceWith(problem(error));
      },
    );
  });
  const keep = button(text.approvals.keep, "", () => {
    remember(KEPT, JSON.stringify({ ...kept(), [path]: names }));
    redraw();
  });
  const lines = broad.map((approval) => `${actionOf(approval)}: ${approval.resource}`);
  return [
    el(
      "div",
      "card warning",
      el("h2", "", icon("warning"), text.approvals.broadTitle),
      el("p", "", text.approvals.broadBody),
      el("pre", "target", lines.join("\n")),
      el("div", "buttons", revoke, keep),
      failure,
    ),
  ];
}

async function revokeAll(path: string, approvals: Approval[]): Promise<void> {
  for (const { id } of approvals) await tell("remove_approval", { id });
  // Ask OpenCode again instead of trusting that it worked.
  old.set(path, await tell<Approval[]>("approvals"));
}

function kept(): Record<string, string> {
  try {
    return JSON.parse(recall(KEPT) ?? "{}") as Record<string, string>;
  } catch {
    return {};
  }
}

function problem(error: unknown): HTMLElement {
  const isMissing = (error as NoticeCode) === "not_installed";
  return el("p", "problem", isMissing ? text.notices.not_installed.opencode : text.approvals.failed);
}
