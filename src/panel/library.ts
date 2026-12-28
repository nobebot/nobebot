import { invoke } from "@tauri-apps/api/core";
import type { Bot, Library, Skill, SkillFile, SkillSource } from "./view";

/** The skills of the profile, and everybody who can use them. */
export function loadLibrary(): Promise<Library> {
  return invoke<Library>("skills");
}

/** Whether a bot only gets what is in `SKILL.md`. Must match `reach` in src-tauri/src/skills/mod.rs. */
export function isTextOnly({ engine, role, may }: Pick<Bot, "engine" | "role" | "may">): boolean {
  return engine === "antigravity" || (role === "custom" && !may.read);
}

/** How a source is called in a list. `own` is the word for what the user has written. */
export function sourceName(source: SkillSource, own: string): string {
  if (source.kind === "own") return own;
  return source.kind === "folder" ? source.path : source.repo;
}

/** The usual short form of a commit. */
export function shortCommit(commit: string): string {
  return commit.slice(0, 7);
}

/** Those with all of the words, in whatever order and place. `simplify` makes texts easier to compare. */
export function searchSkills<S extends Pick<Skill, "name" | "description">>(skills: S[], words: string, simplify: (words: string) => string, more: (skill: S) => string = () => ""): S[] {
  const wanted = simplify(words).split(/\s+/).filter(Boolean);
  return skills.filter((skill) => {
    const content = simplify([skill.name, skill.description, more(skill)].join(" "));
    return wanted.every((word) => content.includes(word));
  });
}

/** `SKILL.md` first, then the scripts, because these are what matters most, and then the rest. */
export function sortFiles<F extends Pick<SkillFile, "path" | "kind">>(files: F[]): F[] {
  const rank = ({ path, kind }: F) => (path === "SKILL.md" ? 0 : kind === "script" ? 1 : 2);
  return [...files].sort((one, other) => rank(one) - rank(other));
}
