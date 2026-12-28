import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

const ROOT = join(import.meta.dirname, "..");
const TAURI = join(ROOT, "src-tauri");
const read = (name: string) => JSON.parse(readFileSync(join(TAURI, name), "utf8"));
const { bundle } = read("tauri.conf.json");
/** Tauri lays it over the other one. */
const linux = read("tauri.linux.conf.json");

test("every installer gets the license texts", () => {
  assert.deepEqual(Object.values(bundle.resources).sort(), [
    "licenses/nobebot-artwork.md",
    "licenses/nobebot.txt",
    "licenses/third-party.txt",
  ]);
  for (const path of Object.keys(bundle.resources)) assert.ok(existsSync(join(TAURI, path)), path);
});

test("the AppImage also gets the texts for its system libraries", () => {
  const files: Record<string, string> = linux.bundle.linux.appimage.files;
  const [target, source] = Object.entries(files)[0]!;
  // The app looks for its files in the folder with this name.
  assert.ok(target.startsWith(`/usr/lib/${linux.productName}/licenses/`));
  // Git may have written the lines in the way of Windows.
  const text = readFileSync(join(TAURI, source), "utf8").replaceAll("\r\n", "\n");
  // What the files of Debian and Ubuntu in usr/share/doc refer to.
  for (const name of ["Apache-2.0", "GPL-2", "GPL-3", "LGPL-2", "LGPL-2.1", "LGPL-3", "MPL-1.1", "MPL-2.0"]) {
    assert.ok(text.includes(`\ncommon-licenses/${name}\n`), name);
  }
});

test("NobeBot is under the unchanged PolyForm Noncommercial License", () => {
  const readText = (path: string) => readFileSync(join(ROOT, path), "utf8").replaceAll("\r\n", "\n");
  // Of https://polyformproject.org/licenses/noncommercial/1.0.0.txt
  assert.equal(
    createHash("sha256").update(readText("LICENSE")).digest("hex"),
    "ffcca38841adb694b6f380647e15f17c446a4d1656fed51a1e2041d064c94cc8",
  );
  const id = "PolyForm-Noncommercial-1.0.0";
  for (const path of ["package.json", "plugins/opencode/package.json"]) assert.equal(JSON.parse(readText(path)).license, id, path);
  assert.equal(JSON.parse(readText("package-lock.json")).packages[""].license, id);
  assert.ok(readText("src-tauri/Cargo.toml").includes(`\nlicense = "${id}"\n`));
  // The libraries keep theirs.
  assert.match(readText("src-tauri/licenses/texts/apache-2.0.txt"), /Apache License\s+Version 2\.0, January 2004/);
});

test("the package has a plain name, and the app keeps its own", () => {
  assert.equal(linux.productName, "nobebot");
  assert.match(readFileSync(join(TAURI, linux.bundle.linux.deb.desktopTemplate), "utf8"), /^Name=NobeBot$/m);
  // The folders with the data of the user are called like this. It must never change.
  assert.equal(read("tauri.conf.json").identifier, "io.github.nobebot.nobebot");
  assert.equal(linux.identifier, undefined);
});
