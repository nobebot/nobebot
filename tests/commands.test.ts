import assert from "node:assert/strict";
import { globSync, readFileSync } from "node:fs";
import { test } from "node:test";

const root = new URL("..", import.meta.url);
const readAll = (pattern: string) =>
  globSync(pattern, { cwd: root }).map((path) => [path, readFileSync(new URL(path, root), "utf8")] as const);

/** What is between the bracket at `start` and its other half, without what is in strings. */
function inside(source: string, start: number): string {
  let depth = 0;
  for (let at = start; at < source.length; at += 1) {
    if ("([{".includes(source[at]!)) depth += 1;
    if (")]}".includes(source[at]!) && (depth -= 1) === 0) return source.slice(start + 1, at);
  }
  throw new Error(`no end: ${source.slice(start, start + 80)}`);
}

/** Splits at the commas that are not in brackets. */
function parts(list: string): string[] {
  const found = [""];
  let depth = 0;
  for (const char of list) {
    if ("([{<".includes(char)) depth += 1;
    if (")]}>".includes(char)) depth -= 1;
    if (char === "," && depth === 0) found.push("");
    else found[found.length - 1] += char;
  }
  return found.map((part) => part.trim()).filter(Boolean);
}

/** What every command has to get. Tauri itself gives them the rest. */
const commands = new Map<string, { needed: string[]; all: string[] }>();
for (const [, source] of readAll("src-tauri/src/**/*.rs")) {
  for (const match of source.matchAll(/#\[tauri::command[^\]]*\]\s*(?:#\[[^\]]*\]\s*)*pub (?:async )?fn (\w+)(?:<[^(]*>)?\(/g)) {
    const own = parts(inside(source, match.index + match[0].length - 1))
      .map((part) => part.split(/:\s*/, 2) as [string, string])
      .filter(([, type]) => !/^(?:tauri::)?(?:State|AppHandle|WebviewWindow|Window|Webview)\b/.test(type))
      .map(([name, type]) => [name.replace(/_(\w)/g, (_, char: string) => char.toUpperCase()), type] as const);
    commands.set(match[1]!, {
      needed: own.filter(([, type]) => !type.startsWith("Option<")).map(([name]) => name),
      all: own.map(([name]) => name),
    });
  }
}

test("every command gets from the pages what it needs", () => {
  let count = 0;
  for (const [path, source] of readAll("src/**/*.ts")) {
    for (const match of source.matchAll(/\b(invoke|tell)(?:<[^(]*>)?\("(\w+)"(, \{)?/g)) {
      const [whole, by, name, hasArgs] = match;
      // `tell` in src/panel/cast.ts adds these.
      const given = by === "tell" ? ["team", "tab"] : [];
      if (hasArgs) {
        const args = parts(inside(source, match.index + whole.length - 1));
        if (args.some((arg) => arg.startsWith("..."))) continue;
        given.push(...args.map((arg) => arg.match(/^\w+/)![0]));
      } else if (source[match.index + whole.length] === ",") continue;
      const command = commands.get(name!);
      assert.ok(command, `${path}: there is no command ${name}`);
      const missing = command.needed.filter((arg) => !given.includes(arg));
      assert.deepEqual(missing, [], `${path}: ${name} does not get everything`);
      count += 1;
    }
  }
  assert.ok(count > 50, `only ${count} calls were found`);
});

/** The commands in a list of src-tauri/permissions. */
function allowed(window: string): string[] {
  const source = readFileSync(new URL(`src-tauri/permissions/${window}.toml`, root), "utf8");
  return [...source.slice(source.indexOf("commands.allow")).matchAll(/"(\w+)"/g)].map((match) => match[1]!);
}

/** What a page may ask for. The dock also calls commands from its menu. */
function called(pattern: string): Set<string> {
  const sources = readAll(pattern).map(([, source]) => source).join("\n");
  return new Set([...sources.matchAll(/\b(?:invoke|tell|leave)(?:<[^(]*>)?\(\s*"(\w+)"/g)].map((match) => match[1]!));
}

test("the dock may use exactly what it needs", () => {
  // src/panel/text.ts asks for the last one, and the dock has its texts from there.
  const needed = [...called("src/dock/**/*.ts"), "use_language"];
  assert.deepEqual(allowed("dock").sort(), needed.sort());
});

test("every command is for a window that uses it", () => {
  const main = readFileSync(new URL("src-tauri/src/main.rs", root), "utf8");
  const start = main.indexOf("generate_handler![") + "generate_handler!".length;
  const all = parts(inside(main, start)).map((path) => path.split("::").at(-1)!);
  const panel = allowed("panel");
  assert.deepEqual(all.filter((name) => !panel.includes(name) && !allowed("dock").includes(name)), []);
  assert.deepEqual(panel.filter((name) => !all.includes(name)), []);
  const missing = [...called("src/panel/**/*.ts")].filter((name) => !panel.includes(name));
  assert.deepEqual(missing, []);
  const sources = readAll("src/panel/**/*.ts").map(([, source]) => source).join("\n");
  assert.deepEqual(panel.filter((name) => !sources.includes(`"${name}"`)), []);
});

test("every window only gets its own list", () => {
  const capabilities = readAll("src-tauri/capabilities/*.json").map(([, source]) => JSON.parse(source));
  const given = capabilities.map(({ windows, permissions }) => [windows, permissions.filter((name: string) => !name.startsWith("core:"))]);
  assert.deepEqual(given.sort(), [
    [["dock"], ["dock-commands"]],
    [["panel"], ["panel-commands"]],
  ]);
});
