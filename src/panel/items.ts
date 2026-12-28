import { showApprovals } from "./approvals";
import { drawClosed } from "./access";
import { botOf, nameOf, partner, tell } from "./cast";
import { button, el } from "./dom";
import { configureButton, drawObstacle, type findObstacle } from "./first-steps";
import { icon } from "./icons";
import { sendKey } from "./keys";
import { drawAttachment } from "./attachments";
import { chooseFolder } from "./known-folders";
import { avatarOf } from "./live";
import { markdown } from "./markdown";
import { noticeText, text } from "./text";
import { workIn } from "./trust";
import type { Bot, Attachment, Card, Item, NoticeCode, Question, Update } from "./view";
import { showView } from "./views";

/** These are part of the normal course of things. */
const quietNotices: NoticeCode[] = [
  "stopped",
  "no_more_orders",
  "no_more_fixes",
  "compacted",
  "new_memory",
  "only_in_team",
  "closed",
  "access_changed",
];

/** The user can do something about these at once. */
const setupNotices: NoticeCode[] = ["not_installed", "not_signed_in", "switched_off"];

/** Draws one thing in the conversation. For orders, see conversation.ts. */
export function drawItem(item: Exclude<Item, { type: "order" }>): HTMLElement {
  switch (item.type) {
    case "user":
      return drawNote(item.text, item.files ?? []);
    case "agent":
      return drawSpeaker(botOf(item.bot), el("div", "answer", markdown(item.text)));
    case "question":
      return drawSpeaker(botOf(item.bot), drawQuestion(item));
    case "notice": {
      const isQuiet = quietNotices.includes(item.code);
      const notice = el("div", isQuiet ? "quiet" : "card warning", noticeText(item.code, item.engine));
      if (item.detail) notice.append(el("p", "detail", item.detail));
      if (item.code === "old_approval") {
        const show = button(text.approvals.show, "", () => void showApprovals());
        notice.append(el("div", "buttons", show));
      }
      if (setupNotices.includes(item.code)) notice.append(el("div", "buttons", configureButton()));
      return notice;
    }
  }
}

function drawSpeaker(bot: Bot, content: HTMLElement): HTMLElement {
  return el("div", "speaker", avatarOf(bot), el("b", "", nameOf(bot)), content);
}

function drawQuestion(question: Question): HTMLElement {
  const label = `${nameOf(botOf(question.bot))} ${text.questions[question.kind]}`;
  const title = el("h2", "", icon(question.kind), label);
  const card = el("div", "card", title, el("pre", "target", question.target));
  if (question.place) card.append(el("p", "", `${text.place} ${question.place}`));

  if (question.answer) {
    card.classList.add("answered");
    card.append(el("p", "", text.answers[question.answer] ?? question.answer));
    if (question.answer === "allow_always") {
      card.append(el("div", "buttons", button(text.approvals.show, "", () => void showApprovals())));
    }
    return card;
  }
  const buttons = question.options.map(({ id, kind }) =>
    button(
      text.choices[kind] ?? kind,
      kind === "allow_once" ? "primary" : "",
      () => void tell("answer_question", { question: question.id, choice: id }),
    ),
  );
  card.append(el("div", "buttons", ...buttons));
  if (question.options.some(({ kind }) => kind === "allow_always")) {
    card.append(el("p", "help", text.alwaysHelp));
  }
  return card;
}

function introduce({ role, job }: Bot): string {
  if (role === "boss") return text.talk.boss;
  const about = role === "custom" ? job : text.bot.permissions[role];
  return `${text.talk.alone} ${about}`;
}

/** What is below the conversation: the first steps, or a decision to make. */
export function drawExtra(
  folder: Update["folder"],
  isEmpty: boolean,
  done: Card | null,
  obstacle: ReturnType<typeof findObstacle>,
): Node[] {
  const extra: Node[] = [];
  if (isEmpty) {
    const bot = partner();
    const title = bot ? nameOf(bot) : text.ask;
    extra.push(el("h2", "ask", title), el("p", "ask-more", bot ? introduce(bot) : text.askMore));
    if (folder?.ready && !obstacle) {
      if (!bot) extra.push(el("p", "ask-more", text.first.example(sendKey())));
      extra.push(el("p", "ask-more", text.commands.tip));
    }
  }
  if (done) {
    const { doneTitle, doneHelp, toChanges } = text.board;
    extra.push(
      el(
        "div",
        "card",
        el("h2", "", icon("done"), doneTitle),
        el("p", "", doneHelp(done.base ?? "")),
        el("div", "buttons", button(toChanges, "primary", () => showView("changes"))),
      ),
    );
  } else if (obstacle) {
    // One step after the other.
    extra.push(drawObstacle(obstacle));
  } else if (!folder) {
    extra.push(
      el(
        "div",
        "card",
        el("p", "", text.folderHelp),
        el("div", "buttons", button(text.chooseFolder, "primary", () => void chooseFolder())),
      ),
    );
  } else if (!folder.exists) {
    extra.push(
      el(
        "div",
        "card warning",
        el("h2", "", icon("warning"), text.missingTitle),
        el("p", "", text.missing(folder.path)),
        el("div", "buttons", button(text.otherFolder, "primary", () => void chooseFolder())),
      ),
    );
  } else if (folder.access === "closed") {
    extra.push(drawClosed(folder, button(text.otherFolder, "", () => void chooseFolder())));
  } else if (!folder.ready) {
    const { path } = folder;
    extra.push(
      el(
        "div",
        "card warning",
        el("h2", "", icon("warning"), folder.trusted ? text.trust.newTitle : text.trust.cardTitle),
        el("p", "", folder.trusted ? text.trust.newCard : text.trust.card),
        el(
          "div",
          "buttons",
          // The folder may be gone, and then another one helps.
          button(text.trust.decide, "primary", () => void workIn(path).catch(chooseFolder)),
          button(text.otherFolder, "", () => void chooseFolder()),
        ),
      ),
    );
  }
  return extra;
}

/** What the user has said, and the files that came with it. */
function drawNote(words: string, files: Attachment[]): HTMLElement {
  const note = el("div", "note", words);
  if (files.length > 0) note.append(el("ul", "attached", ...files.map((file) => el("li", "", drawAttachment(file)))));
  return note;
}
