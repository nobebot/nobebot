/**
 * Writes src-tauri/src/install/tested.json: the versions that NobeBot was tested with, and
 * the checksums of their files. NobeBot installs these files and nothing else.
 * It leaves Codex to the user, so there is only a version of it.
 *
 *   node scripts/tested-versions.ts claude=2.1.357 opencode=2.6.7 antigravity=1.6.3 codex=0.180.0
 *
 * Only after the engine was tested with the version, see docs/roadmap.md. It needs `gpg`.
 * What the publisher has signed is checked here, before a checksum gets into the app.
 */
import { spawnSync } from "node:child_process";
import { createPublicKey, verify } from "node:crypto";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

interface File {
  url: string;
  /** SHA-256 or SHA-512, in hexadecimal digits. */
  hash: string;
  size: number;
}

interface Package {
  name: string;
  /** In the format of npm. */
  integrity: string;
  size: number;
}

interface Tested {
  version: string;
  /** By system, for example `linux-x64-baseline-musl`. */
  files: Record<string, File>;
  npm: { main: Package; parts: Record<string, Package> } | null;
}

const REGISTRY = "https://registry.npmjs.org";
/** From https://registry.npmjs.org/-/npm/v1/keys on 2026-12-24. */
const NPM_KEY = {
  id: "SHA256:DhQ8wR5APBvFHLF/+Tc+AYvPOdTpcIDqOhxsBHRwC7U",
  key: "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEY6Ya7W++7aUPzvMTrezH6Ycx3c+HOKYCcNGybJZSCJq/fd7Qa8uuAKtdIkUQtQiEKERhAmE5lMMJhP8OkDOa2g==",
};
/** From https://code.claude.com/docs/en/setup#binary-integrity-and-code-signing on 2026-12-24. */
const CLAUDE_KEY = "31DDDE24DDFAB679F42D7BD2BAA929FF1A7ECACE";
const CLAUDE = "https://downloads.claude.ai";
/** From https://antigravity.google/cli/install.sh on 2026-12-24. */
const ANTIGRAVITY = "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests";
const ANTIGRAVITY_FILES = "https://storage.googleapis.com/antigravity-public/antigravity-cli/";

async function get(url: string): Promise<Response> {
  const response = await fetch(url, { redirect: "error" });
  if (!response.ok) throw new Error(`${url}: ${response.status}`);
  return response;
}

async function sizeOf(url: string): Promise<number> {
  // npm does not tell the size when asked for the headers only.
  const stop = new AbortController();
  const response = await fetch(url, { redirect: "error", headers: { "accept-encoding": "identity" }, signal: stop.signal });
  const size = Number(response.headers.get("content-length"));
  stop.abort();
  if (!response.ok || !size) throw new Error(`${url}: ${response.status}, no size`);
  return size;
}

/** Asks npm for a package, and checks that npm has signed it. */
async function ask(name: string, version: string): Promise<Package & { tarball: string }> {
  const about = await (await get(`${REGISTRY}/${name.replace("/", "%2f")}/${version}`)).json();
  const { integrity, tarball, signatures } = about.dist;
  const key = createPublicKey({ key: Buffer.from(NPM_KEY.key, "base64"), format: "der", type: "spki" });
  const signed = Buffer.from(`${name}@${version}:${integrity}`);
  const isSigned = signatures.some(
    ({ keyid, sig }: { keyid: string; sig: string }) =>
      keyid === NPM_KEY.id && verify("sha256", signed, key, Buffer.from(sig, "base64")),
  );
  if (!isSigned || !integrity.startsWith("sha512-")) throw new Error(`npm has not signed ${name}@${version}`);
  if (!tarball.startsWith(`${REGISTRY}/${name}/-/`)) throw new Error(`${name} is not on npm: ${tarball}`);
  return { name, integrity, size: await sizeOf(tarball), tarball };
}

function withoutAddress({ name, integrity, size }: Package): Package {
  return { name, integrity, size };
}

/** The key of the app for a system. npm and the publishers say `darwin` and `win32`. */
function system(name: string): string {
  return name.replace("darwin", "macos").replace("win32", "windows").replace("amd64", "x64").replace("_", "-");
}

async function claude(version: string): Promise<Tested> {
  const base = `${CLAUDE}/claude-code-releases/${version}`;
  const folder = mkdtempSync(join(tmpdir(), "nobebot-gpg-"));
  try {
    const save = async (url: string, name: string) => {
      const content = Buffer.from(await (await get(url)).arrayBuffer());
      writeFileSync(join(folder, name), content);
      return content;
    };
    const manifest = JSON.parse((await save(`${base}/manifest.json`, "manifest.json")).toString());
    await save(`${base}/manifest.json.sig`, "manifest.json.sig");
    await save(`${CLAUDE}/keys/claude-code.asc`, "key.asc");
    const gpg = (...args: string[]) =>
      spawnSync("gpg", ["--homedir", folder, "--batch", "--no-autostart", "--status-fd", "1", ...args], { encoding: "utf8" });
    gpg("--import", join(folder, "key.asc"));
    const { status, stdout } = gpg("--verify", join(folder, "manifest.json.sig"), join(folder, "manifest.json"));
    // The last word is the fingerprint of the main key.
    const signer = stdout.match(/^\[GNUPG:\] VALIDSIG .* (\w+)$/m)?.[1];
    if (status !== 0 || signer !== CLAUDE_KEY) throw new Error(`Anthropic has not signed the manifest of ${version}`);
    if (manifest.version !== version) throw new Error(`The manifest is for ${manifest.version}`);

    const files: Tested["files"] = {};
    const parts: Record<string, Package> = {};
    for (const [name, { binary, checksum, size }] of Object.entries<any>(manifest.platforms)) {
      files[system(name)] = { url: `${base}/${name}/${binary}`, hash: checksum, size };
      parts[system(name)] = withoutAddress(await ask(`@anthropic-ai/claude-code-${name}`, version));
    }
    const main = withoutAddress(await ask("@anthropic-ai/claude-code", version));
    return { version, files, npm: { main, parts } };
  } finally {
    rmSync(folder, { recursive: true });
  }
}

/** The official install script takes the program from npm too. */
async function opencode(version: string): Promise<Tested> {
  const files: Tested["files"] = {};
  const parts: Record<string, Package> = {};
  const systems = ["linux", "darwin", "windows"].flatMap((os) => [`${os}-x64`, `${os}-x64-baseline`, `${os}-arm64`]);
  const musl = ["linux-x64-musl", "linux-x64-baseline-musl", "linux-arm64-musl"];
  for (const name of [...systems.filter((name) => !name.includes("arm64-")), ...musl]) {
    const part = await ask(`@opencode/cli-${name}`, version);
    const hash = Buffer.from(part.integrity.slice("sha512-".length), "base64").toString("hex");
    files[system(name)] = { url: part.tarball, hash, size: part.size };
    parts[system(name)] = withoutAddress(part);
  }
  return { version, files, npm: { main: withoutAddress(await ask("@opencode/cli", version)), parts } };
}

/** Google signs nothing here. Only the newest version can be had. */
async function antigravity(version: string): Promise<Tested> {
  const files: Tested["files"] = {};
  for (const name of ["linux_amd64", "linux_arm64", "darwin_amd64", "darwin_arm64", "windows_amd64", "windows_arm64"]) {
    const manifest = await (await get(`${ANTIGRAVITY}/${name}.json`)).json();
    if (manifest.version !== version) throw new Error(`Antigravity is at ${manifest.version} now, not ${version}`);
    if (!manifest.url.startsWith(ANTIGRAVITY_FILES)) throw new Error(`An unexpected address: ${manifest.url}`);
    files[system(name)] = { url: manifest.url, hash: manifest.sha512, size: await sizeOf(manifest.url) };
  }
  return { version, files, npm: null };
}

const versions = Object.fromEntries(process.argv.slice(2).map((arg) => arg.split("=")));
if (!versions.claude || !versions.opencode || !versions.antigravity || !versions.codex) {
  console.error("Say which versions: claude=… opencode=… antigravity=… codex=…");
  process.exit(1);
}
const tested = {
  claude: await claude(versions.claude),
  opencode: await opencode(versions.opencode),
  antigravity: await antigravity(versions.antigravity),
  codex: { version: versions.codex, files: {}, npm: null },
};
const target = new URL("../src-tauri/src/install/tested.json", import.meta.url);
writeFileSync(target, `${JSON.stringify(tested, null, 2)}\n`);
console.log(`Wrote ${target.pathname}`);
