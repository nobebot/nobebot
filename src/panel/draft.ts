import type { Look } from "../../assets/shapes";
import type { Engine, Hire, Player, Recruit, Role, TeamProposal, TeamWish } from "./view";

/** Must match `works_without_tools` in src-tauri/src/agent/engine.rs. */
const WITHOUT_TOOLS: readonly Engine[] = ["opencode", "claude"];

/** Whether a model of this engine can answer without getting to know any tools. */
export function worksWithoutTools(engine: Engine): boolean {
  return WITHOUT_TOOLS.includes(engine);
}

/** A bot that the user can still change. Nobody but the panel knows about it. */
export interface Drafted extends Recruit {
  /** Only here. The app gives out the real ones. */
  id: number;
  look: Look;
  /** What it should have had, see `instead_of` in view.ts. */
  missed: string | null;
}

/** A team before the user has agreed to it. It is only in the memory of the panel. */
export class TeamDraft {
  name = "";
  /** The boss is the first one. */
  bots: Drafted[] = [];
  /** Everybody plays with this one. Their own models are only put aside. */
  shared: Player | null = null;
  #last = 0;
  readonly #lookFor: (others: Look[]) => Look;

  constructor(lookFor: (others: Look[]) => Look) {
    this.#lookFor = lookFor;
  }

  get isEmpty(): boolean {
    return this.bots.length === 0;
  }

  /** What the user has called the team stays, and whoever was there before looks the same. */
  take(proposal: TeamProposal): void {
    this.name ||= proposal.name;
    const before = [...this.bots];
    const claim = (is: (bot: Drafted) => boolean): Drafted | undefined => {
      const index = before.findIndex(is);
      return index < 0 ? undefined : before.splice(index, 1)[0];
    };
    // Those with the same name first, so that nobody else takes their place.
    const known = proposal.bots.map(({ role, name }) => claim((bot) => bot.role === role && bot.name === name));
    proposal.bots.forEach(({ role }, index) => (known[index] ??= claim((bot) => bot.role === role)));
    const looks = known.flatMap((bot) => (bot ? [bot.look] : []));
    this.bots = proposal.bots.map(({ instead_of, ...bot }, index) => {
      let look = known[index]?.look;
      if (!look) looks.push((look = this.#lookFor(looks)));
      return { ...recruit(bot), id: (this.#last += 1), look, missed: this.shared ? null : instead_of };
    });
  }

  /** Nobody can become the boss, or stop being it. */
  change(id: number, change: Partial<Pick<Recruit, "role" | "name" | "why">>): void {
    const bot = this.#find(id);
    if (!bot) return;
    const isAllowed = (change.role ?? bot.role) === "boss" === (bot.role === "boss");
    if (isAllowed) Object.assign(bot, change);
  }

  play(id: number, { engine, model, effort }: Player): void {
    const bot = this.#find(id);
    if (bot) Object.assign(bot, { engine, model, effort, missed: null });
  }

  /** The boss stays, because every team needs one. */
  remove(id: number): void {
    this.bots = this.bots.filter((bot) => bot.id !== id || bot.role === "boss");
  }

  /** What the bot will play with. */
  playerOf({ engine, model, effort }: Player): Player {
    return this.shared ?? { engine, model, effort };
  }

  /** Whoever has a role of its own needs to know what it is for. */
  incomplete(): Drafted | undefined {
    return this.bots.find(({ role, why }) => role === "custom" && !why.trim());
  }

  /** Without a change, it is about a new team. */
  wish(goal: string, folder: string | null, player: Player, change = ""): TeamWish {
    const before = change ? this.#recruits() : [];
    return { goal: goal.trim(), folder, player, shared: this.shared, before, change: change.trim() };
  }

  /** What the app creates. It says nothing about permissions, and neither does the model. */
  hires(): Hire[] {
    return this.#recruits().map((bot, index) => ({ ...bot, ...this.bots[index]!.look }));
  }

  #recruits(): Recruit[] {
    return this.bots.map((bot) => ({ ...recruit(bot), ...this.playerOf(bot) }));
  }

  #find(id: number): Drafted | undefined {
    return this.bots.find((bot) => bot.id === id);
  }
}

/** Only what belongs to it, whatever else has come with it. */
function recruit({ role, name, why, engine, model, effort }: Recruit): Recruit {
  return { role: role as Role, name: name.trim(), why: why.trim(), engine, model, effort };
}
