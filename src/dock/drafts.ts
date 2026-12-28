import type { Bot } from "./view";

interface Sent {
  text: string;
  /** In milliseconds since 1970. */
  at: number;
  /** When the bot has begun with it. */
  began?: number;
}

/** What the user has begun to write to every bot, and what may have to come back. */
export class Drafts {
  #texts = new Map<number, string>();
  #sent = new Map<number, Sent>();

  read(bot: number): string {
    return this.#texts.get(bot) ?? "";
  }

  write(bot: number, text: string): void {
    this.#texts.set(bot, text);
  }

  /** The bot may get it. If not, it has to be kept. */
  send(bot: number, text: string, at: number): void {
    this.#texts.delete(bot);
    this.#sent.set(bot, { text, at });
  }

  /** The user can try it again. What they have written since then is more important. */
  keep(bot: number): void {
    const sent = this.#sent.get(bot);
    this.#sent.delete(bot);
    if (sent && !this.read(bot)) this.#texts.set(bot, sent.text);
  }

  /**
   * Keeps what a bot could not even begin with, for example because its program is not
   * there. Whatever it has done something about is in the conversation.
   */
  follow(bots: Pick<Bot, "id" | "entries">[]): void {
    for (const [id, sent] of [...this.#sent]) {
      const last = bots.find((bot) => bot.id === id)?.entries.at(-1);
      // Not about this message yet.
      if (!last || last.at < sent.at) continue;
      if (last.what === "failed") this.keep(id);
      else if (last.what !== "task" || (sent.began ?? last.at) !== last.at) this.#sent.delete(id);
      else sent.began = last.at;
    }
  }
}
