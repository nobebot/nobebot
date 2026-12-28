import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

import { setUpAccess, showAccess } from "./access";
import { attachedPaths, complainAbout, fileObstacle, forgetAttachments, setUpAttachments, showAttachments } from "./attachments";
import { drawOldApprovals, updateApprovals } from "./approvals";
import { setUpBoard, showBoard } from "./board";
import { updateBots } from "./bot";
import { openCard } from "./card";
import { setUpChanges, showChanges } from "./changes";
import { setUpChatNews, showChatNews } from "./chat-news";
import { nameOf, partner, setCast, tell } from "./cast";
import { button, el, find, fit } from "./dom";
import { followScreen } from "../figure";
import { setUpClosing } from "./closing";
import { followCommands, isChoosingCommand, isCommand, pressInCommands, runCommand, setUpCommands } from "./commands";
import { setUpEditMenu } from "./edit-menu";
import { findObstacle, setUpFirstSteps, welcome } from "./first-steps";
import { followFolder } from "./folders";
import { followPreview } from "./preview";
import { hint, setUpHints } from "./hint";
import { animateIcons, icon } from "./icons";
import { forgetItems, lastMessage, showItems } from "./conversation";
import { drawExtra } from "./items";
import { head } from "./live";
import { setUpLeft } from "./left";
import { followKeyboard } from "./keyboard";
import { isSending as isSendKey, showSendKey } from "./keys";
import { chooseFolder, followKnownFolders } from "./known-folders";
import { recall, remember, showMotion, showTextSize } from "./own";
import { isAtEnd, keepPlace, type SavedPlace } from "./place";
import { keepClear, shadeEdges } from "./shade";
import { setUpSide } from "./side";
import { setUpSkills, showSkills } from "./skills";
import { setUpSound } from "./sound";
import { setUpTabs, showTabs } from "./tabs";
import { setUpTeam, showTeam } from "./team";
import { isInOtherTalk, setUpTeams, showTeams } from "./teams";
import { text } from "./text";
import { setUpTitleBar } from "./title-bar";
import { setUpTools } from "./tools";
import { followTrust } from "./trust";
import type { Card, Refused, Update } from "./view";
import { currentView, followPlace, onView, setUpViews } from "./views";
import { setUpWhose, showWhose } from "./whose";

const talkName = find("talk-name", HTMLElement);
const folder = find("folder", HTMLButtonElement);
const noGit = find("no-git", HTMLElement);
const talk = find("talk", HTMLElement);
const items = find("items", HTMLElement);
const extra = find("extra", HTMLElement);
const composer = find("composer", HTMLFormElement);
const message = find("message", HTMLTextAreaElement);
const send = find("send", HTMLButtonElement);
const stop = find("stop", HTMLButtonElement);
const confirmation = find("confirm-chat", HTMLDialogElement);

/** Unknown until the app has answered. */
let view: Update | undefined;
/** What the user has started to write in the other conversations. */
const drafts = new Map<string, string>(JSON.parse(recall("drafts", sessionStorage) ?? "[]"));
const shadeMessage = shadeEdges(message);
const reading = keepPlace(talk, items, resizeMessage);
/** Where the user was reading before the page has loaded again. */
let before = JSON.parse(recall("place", sessionStorage) ?? "null") as { talk: string; place: SavedPlace } | null;
/** The message was sent, but the app has not taken it yet. */
let isSending = false;

function show(update: Update): void {
  const isOther = view && place(view) !== place(update);
  if (view && isOther) {
    drafts.set(place(view), isSending ? "" : message.value);
    message.value = drafts.get(place(update)) ?? "";
    if (isSending) forgetAttachments(place(view));
    isSending = false;
    confirmation.close();
    forgetItems();
  }
  if (!view) message.value = drafts.get(place(update)) ?? "";
  // A tab that is gone was not left by the user.
  const isGone = view?.team === update.team && !update.tabs.some(({ id }) => id === view!.tab);
  view = update;
  setCast(update);
  if (isOther && !isGone) followPlace();
  showTeams(update);
  showTabs(update);
  showWhose(update);
  const wasAtEnd = isAtEnd(talk);

  showItems(items, update);
  const isEmpty = items.children.length === 0;
  updateApprovals(update, showExtra);
  showExtra();
  talk.classList.toggle("empty", isEmpty);

  showHead();
  updateBots(update);
  followFolder(update);
  followPreview(update);
  followKnownFolders(update);
  followTrust(update);
  showAttachments(update, place(update));

  const isReady = update.phase === "ready";
  const isWorkingHere = !isReady && !isInOtherTalk(update);
  send.hidden = isWorkingHere;
  stop.hidden = !isWorkingHere;
  if (isSending && isWorkingHere) {
    message.value = "";
    isSending = false;
    forgetAttachments();
  }
  resizeMessage();

  if (isOther || wasAtEnd || update.items.some((item) => item.type === "user")) {
    talk.scrollTop = talk.scrollHeight;
  }
  if (before?.talk === place(update)) reading.restore(before.place);
  before = null;
  reading.remember();
  showTeam(update);
  showChanges(update);
  showBoard(update);
  showSkills(update);
  showChatNews(update);
  showAccess(update);
  followCommands(update);
}

/** What the middle of the window is about, and where that is. */
function showHead(): void {
  if (!view) return;
  const isChat = currentView() === "chat";
  const bot = isChat ? partner() : undefined;
  const title = isChat ? (bot ? nameOf(bot) : text.talk.team) : text.views[currentView()];
  talkName.replaceChildren(...(bot ? [head.element] : []), el("span", "", title));
  // The folder of a card belongs to the app, and what matters about it is the branch. The other views are about all cards.
  const card = isChat ? currentCard() : undefined;
  const path = view.card === null ? view.folder?.path : view.board?.folder;
  const label = card?.branch ?? path ?? text.chooseFolder;
  folder.replaceChildren(icon(card ? "branch" : "folder"), el("span", "", label));
  // Another folder would mean another board, but not for a card.
  folder.disabled = view.card !== null && !card;
  hint(folder, card ? text.board.branchOf(card.title) : view.folder && view.card === null ? `${text.changeFolder}: ${label}` : (path ?? text.chooseFolder));
  noGit.hidden = view.card !== null || !view.folder?.exists || view.folder.git;
}

/** The card that this conversation is about. */
function currentCard(): Card | undefined {
  return view?.board?.cards.find(({ id }) => id === view!.card);
}

/** If the user has accepted it, nobody works there any more, and its folder is gone. */
function doneCard(): Card | undefined {
  const card = currentCard();
  return card?.column === "done" ? card : undefined;
}

/** What is below the conversation. */
function showExtra(): void {
  const isEmpty = items.children.length === 0;
  const folder = view?.folder ?? null;
  const obstacle = findObstacle(isEmpty);
  extra.replaceChildren(...drawExtra(folder, isEmpty, doneCard() ?? null, obstacle), ...drawOldApprovals(showExtra));
  // Commands work without a folder as well.
  if (view) message.placeholder = obstacle ? text.first.placeholder : placeholder(view, isEmpty);
}

/** Identifies a conversation. */
function place({ tab, talk }: Update): string {
  return `${tab}/${talk ?? "team"}`;
}

function placeholder(update: Update, isEmpty: boolean): string {
  const bot = partner();
  if (doneCard()) return text.board.doneFirst;
  if (!update.folder) return text.folderFirst;
  if (update.folder.access === "closed") return text.noAccess;
  if (!update.folder.ready) return text.decideFirst;
  if (currentCard()?.doing) return text.board.notNow;
  if (update.phase !== "ready" && !isInOtherTalk(update)) {
    if (bot) return update.waiting ? text.talk.waits(nameOf(bot)) : text.talk.works(nameOf(bot));
    return update.waiting ? text.busyWaiting : text.busy;
  }
  if (bot) return text.talk.write(nameOf(bot));
  return isEmpty ? text.ask : text.continue;
}

/** A bot has one memory for everything, so this is more than it may seem. */
function startOver(): void {
  const bot = partner();
  const talk = view?.talk ?? null;
  const question = bot ? text.talk.clearTitle(nameOf(bot)) : text.talk.clearTeamTitle;
  const title = el("h2", "", icon("warning"), question);
  title.id = "confirm-chat-title";
  const stay = button(text.cancel, "primary", () => confirmation.close());
  const clear = button(text.talk.clear, "", () => {
    void tell("new_chat", { talk });
    confirmation.close();
  });
  const { clearTeamHelp, clearBossHelp, clearHelp } = text.talk;
  const help = !bot ? clearTeamHelp : bot.role === "boss" ? clearBossHelp : clearHelp;
  confirmation.replaceChildren(title, el("p", "", help), el("div", "buttons", stay, clear));
  confirmation.showModal();
  stay.focus();
}

/** Nobody has worked on the last message, so the user can send it again. */
function writeAgain(): void {
  message.value ||= lastMessage();
  resizeMessage();
  message.focus();
}

/** Lets the field grow with its text. */
function resizeMessage(): void {
  fit(message);
  shadeMessage();
  const isPossible = !doneCard() && view?.folder?.ready && view.phase === "ready" && !view.blocked && !currentCard()?.doing;
  const obstacle = fileObstacle();
  send.disabled = !isCommand() && (message.value.trim() === "" || !isPossible || obstacle !== "");
  hint(send, obstacle);
}

followScreen();
window.addEventListener("resize", resizeMessage);
showTextSize();
showMotion();
followKeyboard();
animateIcons();
setUpHints();
// First, because the title bar has to know which dialog is on top.
setUpClosing();
setUpTitleBar();
setUpEditMenu();
shadeEdges(talk, items, extra);
keepClear(message);
noGit.append(icon("warning"), el("span", "", text.noGit));
hint(noGit, text.trust.noGitTitle);
send.append(icon("send"));
send.setAttribute("aria-label", text.send);
stop.append(icon("stop"));
stop.setAttribute("aria-label", text.stop);
showSendKey();
hint(stop, text.stop);
message.setAttribute("aria-label", text.ask);

folder.addEventListener("click", () => {
  const card = currentCard();
  if (card) openCard(card);
  else void chooseFolder();
});
stop.addEventListener("click", () => void tell("stop_agent"));
message.addEventListener("input", resizeMessage);
message.addEventListener("keydown", (event) => {
  if (event.isComposing) return;
  if (pressInCommands(event)) return event.preventDefault();
  if (!isSendKey(event, isChoosingCommand())) return;
  event.preventDefault();
  composer.requestSubmit();
});
composer.addEventListener("submit", (event) => {
  event.preventDefault();
  if (isCommand()) return runCommand();
  if (view?.phase !== "ready" || send.disabled) return;
  isSending = true;
  const of = place(view);
  tell("send_message", { talk: view.talk, text: message.value, files: attachedPaths() }).catch((refused: Refused) => {
    if (!view || place(view) !== of) return;
    isSending = false;
    complainAbout(refused);
  });
});
// A new language or another profile loads the page again.
window.addEventListener("pagehide", () => {
  if (view) {
    drafts.set(place(view), isSending ? "" : message.value);
    remember("place", JSON.stringify({ talk: place(view), place: reading.save() }), sessionStorage);
  }
  remember("drafts", JSON.stringify([...drafts]), sessionStorage);
});
document.addEventListener("visibilitychange", () => void invoke("visibility_changed"));
// The user may have just run `git init`.
window.addEventListener("focus", () => void tell("refresh_folder"));

// Listen first, so that no change is lost.
await listen<Update>("panel", ({ payload }) => show(payload));
setUpTeams();
setUpTabs(startOver);
setUpCommands(startOver);
setUpLeft();
setUpViews();
setUpSide();
setUpWhose();
setUpBoard();
setUpChanges();
setUpSkills();
setUpChatNews();
onView(showHead);
setUpAccess();
setUpAttachments(resizeMessage);
setUpFirstSteps(() => view && showExtra(), writeAgain);
await setUpTeam();
await setUpTools();
await setUpSound();
await invoke("panel_ready");
await welcome();
