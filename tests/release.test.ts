import assert from "node:assert/strict";
import { createHash, generateKeyPairSync, randomBytes, sign } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import { listFor, notesFor, readKey, SYSTEMS, versionOf } from "../scripts/release.ts";

// Git gives the files other line ends on Windows.
const read = (path: string) =>
  readFileSync(new URL(`../${path}`, import.meta.url), "utf8").replaceAll("\r\n", "\n");

/** Only for this test, in the format of the Tauri command line. */
function temporaryKey() {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const id = randomBytes(8);
  const raw = publicKey.export({ format: "der", type: "spki" }).subarray(-32);
  const pack = (...lines: string[]) => Buffer.from(`${lines.join("\n")}\n`).toString("base64");
  const line = (kind: string, bytes: Buffer) => Buffer.concat([Buffer.from(kind), id, bytes]).toString("base64");
  return {
    text: pack("untrusted comment: test", line("Ed", raw)),
    sign(content: Buffer, version: string): string {
      const own = sign(null, createHash("blake2b512").update(content).digest(), privateKey);
      const said = `timestamp:1\tfile:x\tversion:${version}`;
      const all = sign(null, Buffer.concat([own, Buffer.from(said)]), privateKey).toString("base64");
      return pack("untrusted comment: test", line("ED", own), `trusted comment: ${said}`, all);
    },
  };
}

test("the next release has a list of changes, and all files name the same version", () => {
  const { version } = JSON.parse(read("package.json"));
  assert.equal(versionOf(`v${version}`, read("package.json"), read("src-tauri/Cargo.toml")), version);
  assert.ok(notesFor(version, read("CHANGELOG.md")).length > 0);
  assert.throws(() => versionOf("v99.0.0", read("package.json"), read("src-tauri/Cargo.toml")), /package\.json says/);
  for (const tag of ["0.1.0", "v0.1", "v0.1.0-beta.1", "vv0.1.0"]) assert.throws(() => versionOf(tag, "{}", ""), /not a tag/);
});

test("the list of changes belongs to one version", () => {
  const changelog = "# Changelog\n\n## 0.2.0\n\n### New\n\n- Two\n\n## 0.1.0\n\n- One\n\n## 0.0.9\n";
  assert.equal(notesFor("0.2.0", changelog), "### New\n\n- Two");
  assert.equal(notesFor("0.1.0", changelog.replaceAll("\n", "\r\n")), "- One");
  for (const version of ["0.0.9", "0.1", "0.3.0"]) assert.throws(() => notesFor(version, changelog), /does not say/);
});

test("only files with the right signature get on the list", () => {
  const folder = mkdtempSync(join(tmpdir(), "nobebot-release-"));
  try {
    const [key, other] = [temporaryKey(), temporaryKey()];
    const put = (name: string, content: string, signature: string) => {
      writeFileSync(join(folder, name), content);
      writeFileSync(join(folder, `${name}.sig`), `${signature}\n`);
    };
    const list = () => listFor("0.2.0", folder, readKey(key.text), "- Two", new Date(0));
    assert.throws(list, /nothing to release/);

    const image = key.sign(Buffer.from("linux"), "0.2.0");
    const setup = key.sign(Buffer.from("windows"), "0.2.0");
    put("nobebot_0.2.0_amd64.AppImage", "linux", image);
    put("NobeBot_0.2.0_x64-setup.exe", "windows", setup);
    writeFileSync(join(folder, "nobebot_0.2.0_amd64.deb"), "only to download");
    const from = "https://github.com/nobebot/nobebot/releases/download/v0.2.0";
    assert.deepEqual(list(), {
      version: "0.2.0",
      notes: "- Two",
      pub_date: "1970-01-01T00:00:00.000Z",
      platforms: {
        "linux-x86_64": { url: `${from}/nobebot_0.2.0_amd64.AppImage`, signature: image },
        "windows-x86_64": { url: `${from}/NobeBot_0.2.0_x64-setup.exe`, signature: setup },
      },
    });

    const wrong = (signature: string, content: string, message: RegExp) => {
      put("nobebot_0.2.0_amd64.AppImage", content, signature);
      assert.throws(list, message);
    };
    wrong(other.sign(Buffer.from("linux"), "0.2.0"), "linux", /another key/);
    wrong(image, "changed", /does not fit/);
    wrong(key.sign(Buffer.from("linux"), "0.1.0"), "linux", /not for version/);
    wrong("", "linux", /format of minisign/);
    const lines = Buffer.from(key.sign(Buffer.from("linux"), "0.1.0"), "base64").toString();
    wrong(Buffer.from(lines.replace("0.1.0", "0.2.0")).toString("base64"), "linux", /changed the comment/);
    rmSync(join(folder, "nobebot_0.2.0_amd64.AppImage.sig"));
    assert.throws(list, /not signed/);
  } finally {
    rmSync(folder, { recursive: true });
  }
});

test("the public key in the app is empty until there is one, or right", () => {
  const { pubkey } = JSON.parse(read("src-tauri/tauri.conf.json")).plugins.updater;
  if (pubkey) readKey(pubkey);
  else assert.throws(() => readKey(pubkey), /no public key/);
});

test("the key for signing is only in the workflow for a release", () => {
  const release = read(".github/workflows/release.yml");
  assert.ok(!(read(".github/workflows/ci.yml") + read(".github/actions/build-app/action.yml")).includes("secrets."));
  // Nothing but a tag starts it, and only one job with an environment of its own can read the key.
  assert.match(release, /^on:\n  push:\n    tags: \["v\*"\]\n\n/m);
  const jobs = release.split(/^  (?=\w+:\n)/m).filter((job) => job.includes("secrets."));
  assert.equal(jobs.length, 1);
  assert.match(jobs[0]!, /^sign:\n[^]*    environment: release\n/);
  assert.match(release, /gh release create [^\n]*--draft/);
});

test("a release can name every system that the app has code for", () => {
  const systems = /^  SYSTEMS: (.+)$/m.exec(read(".github/workflows/release.yml"))![1]!.split(" ");
  for (const system of systems) assert.ok(SYSTEMS[system], system);
});
