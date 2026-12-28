import { invoke } from "@tauri-apps/api/core";
import { button, el, fit } from "./dom";
import { worksWithoutTools } from "./draft";
import { hint } from "./hint";
import { icon, type IconName } from "./icons";
import { text } from "./text";
import type { Bot, Engine, WriterProblem } from "./view";

/** Never used twice, so that nobody stops somebody else. */
let last = 0;

/** For another model that writes something, see `cancelWriting`. */
export function nextRequest(): number {
  return (last += 1);
}

export function cancelWriting(request: number): void {
  void invoke("cancel_writing", { request });
}

/** What went wrong, for the user. Nothing if that was what they wanted. */
export function describeProblem({ code, detail }: WriterProblem, engine: Engine): string {
  if (code === "cancelled") return "";
  const problem = text.writer.problems[code].replace("{engine}", text.engines[engine]);
  return detail ? `${problem} ${detail}` : problem;
}

/**
 * Lets the model of a bot turn a few words about it into a role. The words stay until the
 * new text is there, and can be brought back. Only the dialog saves anything.
 */
export class RoleWriter {
  /** Next to the name of the field. */
  readonly element = el("div", "writer");
  /** Below the field. Says how it goes, and brings the old words back. */
  readonly status = el("div", "with-tools");
  readonly #field: HTMLTextAreaElement;
  readonly #news = el("p", "about");
  readonly #read: () => Bot;
  readonly #write = tool("write", text.writer.write, () => void this.#ask());
  readonly #stop = tool("stop", text.writer.stop, () => this.#cancel(true));
  readonly #undo = tool("undo", text.writer.undo, () => this.#bringBack());
  #engine: Engine = "opencode";
  /** The one that is written now. */
  #request: number | undefined;
  /** What the user has written, if it is not there any more. */
  #before: string | undefined;

  /** `read` is the bot as it is in the dialog. */
  constructor(field: HTMLTextAreaElement, read: () => Bot) {
    this.#field = field;
    this.#read = read;
    this.element.append(this.#stop, this.#write);
    this.#news.id = `${field.id}-status`;
    this.#news.setAttribute("role", "status");
    this.status.append(this.#news, el("div", "writer", this.#undo));
    hint(this.#undo, text.writer.undoHelp);
    field.addEventListener("input", () => this.#show());
  }

  /** For another bot, or when the dialog closes. */
  reset(): void {
    this.#cancel(false);
    this.#before = undefined;
    this.#news.textContent = "";
    this.#show();
  }

  /** What an engine has begun is not for another one. */
  setEngine(engine: Engine): void {
    if (engine !== this.#engine) this.#cancel(false);
    this.#engine = engine;
    this.#show();
  }

  async #ask(): Promise<void> {
    const bot = this.#read();
    const request = nextRequest();
    this.#request = request;
    this.#news.textContent = text.writer.writes;
    this.#show();
    this.#stop.focus();
    let written: string | undefined;
    let problem = "";
    try {
      written = await invoke<string>("write_role", { request, bot });
    } catch (error) {
      problem = describeProblem(error as WriterProblem, bot.engine);
    }
    // The user has cancelled it, or gone on to something else.
    if (this.#request !== request) return;
    this.#request = undefined;
    const hadFocus = document.activeElement === this.#stop || document.activeElement === document.body;
    if (written !== undefined) {
      this.#before = this.#field.value;
      this.#fill(written);
    }
    this.#news.textContent = written === undefined ? problem : text.writer.written;
    this.#show();
    if (hadFocus) this.#field.focus();
    this.status.scrollIntoView({ block: "nearest" });
  }

  #cancel(isFocused: boolean): void {
    if (this.#request === undefined) return;
    cancelWriting(this.#request);
    this.#request = undefined;
    this.#news.textContent = "";
    this.#show();
    if (isFocused) this.#field.focus();
  }

  #bringBack(): void {
    this.#fill(this.#before ?? "");
    this.#before = undefined;
    this.#news.textContent = "";
    this.#show();
    this.#field.focus();
  }

  #fill(value: string): void {
    this.#field.value = value;
    fit(this.#field);
    this.#field.dispatchEvent(new Event("input"));
  }

  #show(): void {
    const isWriting = this.#request !== undefined;
    this.element.hidden = !worksWithoutTools(this.#engine);
    this.#field.readOnly = isWriting;
    this.#field.setAttribute("aria-busy", String(isWriting));
    this.#write.hidden = isWriting;
    this.#stop.hidden = !isWriting;
    this.#undo.hidden = isWriting || this.#before === undefined;
    this.status.hidden = !this.#news.textContent && this.#undo.hidden;
    const isEmpty = !this.#field.value.trim();
    this.#write.disabled = isEmpty;
    hint(this.#write, isEmpty ? text.writer.empty : text.writer.help);
  }
}

function tool(name: IconName, label: string, act: () => void): HTMLButtonElement {
  const element = button("", "small", act);
  element.append(icon(name), el("span", "", label));
  return element;
}
