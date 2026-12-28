import assert from "node:assert/strict";
import { globSync, readFileSync } from "node:fs";
import { test } from "node:test";

const root = new URL("..", import.meta.url);
const read = (path: string) => readFileSync(new URL(path, root), "utf8");
const files = globSync("src/panel/*.ts", { cwd: root }).map((path) => [path, read(path)] as const);

test("only one place decides how dialogs close", () => {
  const dialogs = [...read("panel.html").matchAll(/<dialog id="([^"]+)"/g)].map(([, id]) => id);
  assert.ok(dialogs.length > 15);
  for (const [path, source] of files) {
    if (path.endsWith("closing.ts")) continue;
    assert.doesNotMatch(source, /addEventListener\("cancel"/, path);
    // A dialog that nobody can close would need this.
    assert.doesNotMatch(source, /\.closedBy\b|"closedby"/, path);
  }
  // This one fills the window. All others are treated alike.
  const names = dialogs.filter((id) => read("src/panel/closing.ts").includes(`"${id}"`));
  assert.deepEqual(names, ["settings"]);
});

test("closing a dialog does not tell the app anything", () => {
  assert.doesNotMatch(read("src/panel/closing.ts"), /invoke|tell\(/);
});

test("the way out of a form asks about unsaved text", () => {
  const forms = files.filter(([path, source]) => source.includes("guard(dialog, () => unsaved("));
  assert.equal(forms.length, 9);
  for (const [path, source] of forms) {
    assert.ok(source.includes("leave(dialog)"), path);
    // The main button of a question is "Cancel" as well, and there is nothing to lose.
    assert.doesNotMatch(source, /button\(text\.cancel, "", \(\) => dialog\.close\(\)\)/, path);
  }
});

test("every dialog that the panel opens is on the page", () => {
  const html = read("panel.html");
  for (const [path, source] of files) {
    if (!source.includes(".showModal()")) continue;
    const ids = [...source.matchAll(/find\("([^"]+)", HTMLDialogElement\)/g)].map(([, id]) => id);
    assert.ok(ids.length > 0, path);
    for (const id of ids) assert.ok(html.includes(`<dialog id="${id}"`), `${path}: ${id}`);
  }
});
