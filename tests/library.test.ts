import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import { isTextOnly, searchSkills, sortFiles, sourceName } from "../src/panel/library.ts";
import type { Bot } from "../src/panel/view.ts";

const read = (path: string) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const skills = [
  { name: "tea", description: "Boils water", source: "octo/drinks" },
  { name: "bread", description: "Bakes with WATER", source: "Own" },
];

test("finds skills by all words, wherever they are", () => {
  const find = (words: string) => searchSkills(skills, words, (words) => words.toLowerCase(), ({ source }) => source).map(({ name }) => name);
  assert.deepEqual(find(""), ["tea", "bread"]);
  assert.deepEqual(find(" water "), ["tea", "bread"]);
  assert.deepEqual(find("water octo"), ["tea"]);
  assert.deepEqual(find("coffee"), []);
});

test("shows first what matters most", () => {
  const files = [{ path: "a.md", kind: "text" }, { path: "z.sh", kind: "script" }, { path: "SKILL.md", kind: "text" }] as const;
  assert.deepEqual(sortFiles([...files]).map(({ path }) => path), ["SKILL.md", "z.sh", "a.md"]);
});

test("says where a skill comes from", () => {
  assert.equal(sourceName({ kind: "own" }, "Mine"), "Mine");
  assert.equal(sourceName({ kind: "folder", path: "~/x" }, "Mine"), "~/x");
  assert.equal(sourceName({ kind: "github", repo: "a/b", reference: null, commit: "1", path: "" }, "Mine"), "a/b");
});

test("knows who cannot open the files of a skill", () => {
  const nothing = { read: false, edit: false, run: false };
  const bot = (engine: Bot["engine"], role: Bot["role"], read = false) => isTextOnly({ engine, role, may: { ...nothing, read } });
  assert.ok(bot("antigravity", "builder"));
  assert.ok(bot("claude", "custom"));
  assert.ok(!bot("claude", "custom", true));
  assert.ok(!bot("codex", "reviewer"));
});

test("the limits are the same on both sides", () => {
  const rust = read("src-tauri/src/skills/format.rs");
  const panel = read("src/panel/skill-dialog.ts");
  for (const name of ["MAX_NAME", "MAX_DESCRIPTION"]) {
    const value = new RegExp(`const ${name}: usize = (\\d+);`).exec(rust)?.[1];
    assert.ok(value && panel.includes(`const ${name} = ${value};`), name);
  }
});
