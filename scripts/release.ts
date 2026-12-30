/**
 * What .github/workflows/release.yml needs to know. See docs/releasing.md.
 *
 *   node scripts/release.ts plan v0.2.0 linux windows   checks the tag, and says what to build
 *   node scripts/release.ts notes 0.2.0                 the list of changes from CHANGELOG.md
 *   node scripts/release.ts list 0.2.0 folder           checks the signatures of the files in the
 *                                                       folder, and writes latest.json there
 */
import { createHash, createPublicKey, verify } from "node:crypto";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const ROOT = join(import.meta.dirname, "..");
const read = (path: string) => readFileSync(join(ROOT, path), "utf8");
const DOWNLOADS = "https://github.com/noberun/nobebot/releases/download";

interface System {
  /** What the updater calls it. */
  target: string;
  /** How the file ends that replaces an installed version. */
  update: string;
  name: string;
  runner: string;
  bundles: string;
  artifact: string;
}

/** Those that NobeBot has code for. release.yml says which of them are released. */
export const SYSTEMS: Record<string, System> = {
  linux: {
    target: "linux-x86_64",
    update: ".AppImage",
    name: "Linux x64",
    runner: "ubuntu-24.04",
    bundles: "deb,appimage",
    artifact: "nobebot-linux-x64",
  },
  windows: {
    target: "windows-x86_64",
    update: "-setup.exe",
    name: "Windows x64",
    runner: "windows-latest",
    bundles: "nsis",
    artifact: "nobebot-windows-x64",
  },
  macos: {
    target: "darwin-aarch64",
    update: ".app.tar.gz",
    name: "macOS arm64",
    runner: "macos-latest",
    bundles: "app,dmg",
    artifact: "nobebot-macos-arm64",
  },
};

/** What has changed in a version. */
export function notesFor(version: string, changelog: string): string {
  const [, ...sections] = `\n${changelog.replaceAll("\r\n", "\n")}`.split("\n## ");
  const section = sections.find((text) => text.split("\n", 1)[0]!.trim() === version);
  const notes = section?.slice(section.indexOf("\n") + 1).trim();
  if (!section?.includes("\n") || !notes) throw new Error(`CHANGELOG.md does not say what is new in ${version}.`);
  return notes;
}

/** The version of a tag, if all files agree about it. */
export function versionOf(tag: string, npm: string, cargo: string): string {
  const version = /^v(\d+\.\d+\.\d+)$/.exec(tag)?.[1];
  if (!version) throw new Error(`${tag} is not a tag such as v0.2.0.`);
  const known = { "package.json": JSON.parse(npm).version, "src-tauri/Cargo.toml": /^version = "(.+)"$/m.exec(cargo)?.[1] };
  for (const [file, other] of Object.entries(known)) {
    if (other !== version) throw new Error(`The tag says ${version}, but ${file} says ${other}.`);
  }
  return version;
}

/** The parts of a file in the format of minisign, which Tauri keeps in Base64 once more. */
function unpack(text: string, lines: number): string[] {
  const parts = Buffer.from(text, "base64").toString().trimEnd().split("\n");
  if (parts.length !== lines) throw new Error("This is not in the format of minisign.");
  return parts;
}

interface Key {
  id: Buffer;
  key: ReturnType<typeof createPublicKey>;
}

export function readKey(text: string): Key {
  if (!text) throw new Error("There is no public key in src-tauri/tauri.conf.json, see docs/releasing.md.");
  const bytes = Buffer.from(unpack(text, 2)[1]!, "base64");
  if (bytes.length !== 42 || bytes.toString("latin1", 0, 2) !== "Ed") throw new Error("This is not a public key of Tauri.");
  // What Node needs before the 32 bytes of the key itself.
  const der = Buffer.concat([Buffer.from("302a300506032b6570032100", "hex"), bytes.subarray(10)]);
  return { id: bytes.subarray(2, 10), key: createPublicKey({ key: der, format: "der", type: "spki" }) };
}

/** Does the same as the app. A wrong signature would keep everybody on their old version. */
export function checkSignature(content: Buffer, signature: string, { id, key }: Key, version: string): void {
  const [, main, comment, all] = unpack(signature, 4);
  const bytes = Buffer.from(main!, "base64");
  if (bytes.length !== 74 || bytes.toString("latin1", 0, 2) !== "ED") throw new Error("This is not a signature of Tauri.");
  if (!bytes.subarray(2, 10).equals(id)) throw new Error("The signature belongs to another key than the one in the app.");
  const own = bytes.subarray(10);
  const hash = createHash("blake2b512").update(content).digest();
  if (!verify(null, hash, key, own)) throw new Error("The signature does not fit to the file.");
  const said = comment!.replace("trusted comment: ", "");
  if (!verify(null, Buffer.concat([own, Buffer.from(said)]), key, Buffer.from(all!, "base64"))) {
    throw new Error("Somebody has changed the comment of the signature.");
  }
  // The app refuses other versions, see `requireSignedVersion` in tauri.conf.json.
  if (!said.split("\t").includes(`version:${version}`)) throw new Error(`The signature is not for version ${version}.`);
}

/** What the app gets when it looks for a new version. */
export function listFor(version: string, folder: string, key: Key, notes: string, date = new Date()): object {
  const files = readdirSync(folder);
  const platforms = Object.values(SYSTEMS).flatMap(({ target, update }) => {
    const names = files.filter((name) => name.endsWith(update));
    if (names.length === 0) return [];
    const [name] = names;
    if (names.length > 1 || !name!.includes(`_${version}_`)) throw new Error(`These are not the files of ${version}: ${names.join(", ")}`);
    const path = join(folder, name!);
    if (!existsSync(`${path}.sig`)) throw new Error(`${name} is not signed.`);
    const signature = readFileSync(`${path}.sig`, "utf8").trim();
    checkSignature(readFileSync(path), signature, key, version);
    return [[target, { url: `${DOWNLOADS}/v${version}/${name}`, signature }] as const];
  });
  if (platforms.length === 0) throw new Error("There is nothing to release.");
  return { version, notes, pub_date: date.toISOString(), platforms: Object.fromEntries(platforms) };
}

const publicKey = () => readKey(JSON.parse(read("src-tauri/tauri.conf.json")).plugins.updater.pubkey);

function run([command, first = "", ...rest]: string[]): void {
  if (command === "plan" && rest.length > 0) {
    const version = versionOf(first, read("package.json"), read("src-tauri/Cargo.toml"));
    notesFor(version, read("CHANGELOG.md"));
    // Before the long part, because nothing can be released without it.
    publicKey();
    const builds = rest.map((name) => {
      const system = SYSTEMS[name];
      if (!system) throw new Error(`There is no system ${name}.`);
      const { target, update, ...build } = system;
      return build;
    });
    console.log(`version=${version}\nbuilds=${JSON.stringify(builds)}`);
  } else if (command === "notes" && rest.length === 0) {
    console.log(notesFor(first, read("CHANGELOG.md")));
  } else if (command === "list" && rest.length === 1) {
    const list = listFor(first, rest[0]!, publicKey(), notesFor(first, read("CHANGELOG.md")));
    writeFileSync(join(rest[0]!, "latest.json"), `${JSON.stringify(list, null, 2)}\n`);
  } else {
    throw new Error("Usage: node scripts/release.ts plan <tag> <system>… | notes <version> | list <version> <folder>");
  }
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  try {
    run(process.argv.slice(2));
  } catch (error) {
    console.error(error instanceof Error ? error.message : error);
    process.exitCode = 1;
  }
}
