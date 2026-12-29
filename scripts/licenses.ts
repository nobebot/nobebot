/**
 * Writes src-tauri/licenses/third-party.txt: the license texts of everything that is built
 * into NobeBot. The installers put it next to the app.
 *
 *   node scripts/licenses.ts          after changing Cargo.lock or package-lock.json
 *   node scripts/licenses.ts --check  fails if the file is not up to date
 *   node scripts/licenses.ts --rust   also takes the texts of the installed Rust, for a release
 *
 * It needs `npm ci`. A library without a text of its own needs one in TEXTS, or this stops.
 */
import { execFile } from "node:child_process";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { promisify } from "node:util";

interface Part {
  name: string;
  license: string;
  source: string;
  texts: string[];
}

interface Metadata {
  packages: {
    id: string;
    name: string;
    version: string;
    license: string | null;
    source: string | null;
    manifest_path: string;
    targets: { kind: string[] }[];
  }[];
  resolve: { root: string; nodes: { id: string; deps: { pkg: string; dep_kinds: { kind: string | null }[] }[] }[] };
}

const ROOT = join(import.meta.dirname, "..");
const LICENSES = join(ROOT, "src-tauri/licenses");
const OUTPUT = join(LICENSES, "third-party.txt");
const RUST = "rust-standard-library.txt";
/** The systems that CI builds installers for. */
const TARGETS = ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc", "aarch64-apple-darwin"];

const APACHE = "apache-2.0.txt";
/**
 * For crates that come without a text: a file in src-tauri/licenses/texts, from the
 * repository of the crate. Where there is a choice of licenses, it is Apache-2.0.
 */
const TEXTS: Record<string, string> = {
  "alloc-stdlib": "alloc-stdlib.txt",
  block2: "objc2.txt",
  dispatch2: APACHE,
  dlopen2: "dlopen2.txt",
  "libappindicator-sys": APACHE,
  "mac-notification-sys": APACHE,
  objc2: "objc2.txt",
  "objc2-app-kit": APACHE,
  "objc2-core-foundation": APACHE,
  "objc2-core-graphics": APACHE,
  "objc2-encode": "objc2.txt",
  "objc2-exception-helper": APACHE,
  "objc2-foundation": "objc2.txt",
  "objc2-io-surface": APACHE,
  "objc2-osa-kit": APACHE,
  "objc2-quartz-core": APACHE,
  "objc2-security": APACHE,
  "objc2-service-management": APACHE,
  "objc2-uniform-type-identifiers": APACHE,
  "objc2-web-kit": APACHE,
  selectors: "mpl-2.0.txt",
  "webview2-com": "webview2-com.txt",
  "webview2-com-sys": "webview2-com.txt",
};

const run = promisify(execFile);
const read = (path: string) => readFileSync(path, "utf8").replaceAll("\r\n", "\n").replace(/^\uFEFF/, "");
const text = (name: string) => read(join(LICENSES, "texts", name));
const byName = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);

/** The license files in a folder, also of code that a library has taken from others. */
function licenseFiles(folder: string): string[] {
  return readdirSync(folder, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile() && /^(licen[sc]e|copying|copyright|notice|unlicense)/i.test(entry.name))
    .filter((entry) => !/\.(spdx|rs|html|json|toml|py)$/i.test(entry.name))
    .map((entry) => join(entry.parentPath, entry.name))
    .filter((path) => !/[\\/](node_modules|tests?|examples|benches)[\\/]/.test(relative(folder, path)))
    .sort(byName);
}

/** What ends up in the program: no build scripts, tests or macros. */
async function crates(target: string): Promise<Part[]> {
  const { stdout } = await run(
    "cargo",
    ["metadata", "--locked", "--format-version", "1", "--filter-platform", target, "--manifest-path", "src-tauri/Cargo.toml"],
    { cwd: ROOT, maxBuffer: 2 ** 28 },
  );
  const { packages, resolve }: Metadata = JSON.parse(stdout);
  const byId = new Map(packages.map((crate) => [crate.id, crate]));
  const nodes = new Map(resolve.nodes.map((node) => [node.id, node]));
  const seen = new Set([resolve.root]);
  for (const id of seen) {
    for (const { pkg, dep_kinds } of nodes.get(id)!.deps) {
      const macro = byId.get(pkg)!.targets.some(({ kind }) => kind.includes("proc-macro"));
      if (!macro && dep_kinds.some(({ kind }) => kind === null)) seen.add(pkg);
    }
  }
  return [...seen].map((id) => byId.get(id)!).filter(({ source }) => source !== null).map((crate) => {
    const files = licenseFiles(dirname(crate.manifest_path)).map(read);
    const own = TEXTS[crate.name];
    if (files.length === 0 && own === undefined) {
      throw new Error(`${crate.name} ${crate.version} has no license text. Add one to TEXTS in scripts/licenses.ts.`);
    }
    if (files.length > 0 && own !== undefined) {
      throw new Error(`${crate.name} ${crate.version} has a license text now. Remove it from TEXTS in scripts/licenses.ts.`);
    }
    return {
      name: `${crate.name} ${crate.version}`,
      license: crate.license ?? "see the text",
      source: `https://crates.io/crates/${crate.name}/${crate.version}`,
      texts: files.length > 0 ? files : [text(own!)],
    };
  });
}

function npmPackages(): Part[] {
  const lock: { packages: Record<string, { version: string; license?: string; dev?: boolean }> } = JSON.parse(
    read(join(ROOT, "package-lock.json")),
  );
  return Object.entries(lock.packages)
    .filter(([path, { dev }]) => path !== "" && !dev)
    .map(([path, { version, license }]) => {
      const name = path.replace(/^.*node_modules\//, "");
      const files = licenseFiles(join(ROOT, path)).map(read);
      if (files.length === 0) throw new Error(`${name} ${version} has no license text.`);
      return {
        name: `${name} ${version}`,
        license: license ?? "see the text",
        source: `https://www.npmjs.com/package/${name}/v/${version}`,
        texts: files,
      };
    });
}

function others(): Part[] {
  const vite = read(join(ROOT, "node_modules/vite/LICENSE.md")).split("# Licenses of bundled dependencies")[0]!;
  return [
    { name: "Lobe Icons", license: "MIT", source: "https://github.com/lobehub/lobe-icons", texts: [text("lobe-icons.txt")] },
    { name: "lucide-animated", license: "MIT", source: "https://github.com/pqoqubbw/icons", texts: [text("lucide-animated.txt")] },
    { name: "Microsoft WebView2 loader, on Windows", license: "BSD-3-Clause", source: "https://www.nuget.org/packages/Microsoft.Web.WebView2", texts: [text("webview2-sdk.txt")] },
    { name: "NSIS, in the installer for Windows", license: "Zlib, bzip2 and CPL-1.0", source: "https://nsis.sourceforge.io", texts: [text("nsis.txt")] },
    { name: "NSIS plugin of Tauri, in the installer for Windows", license: "MIT OR Apache-2.0", source: "https://github.com/tauri-apps/nsis-tauri-utils", texts: [text("nsis-tauri-utils.txt")] },
    { name: "Rust standard library", license: "MIT OR Apache-2.0, and others", source: "https://github.com/rust-lang/rust", texts: [text(RUST)] },
    { name: "Vite, the code that it adds to pages", license: "MIT", source: "https://github.com/vitejs/vite", texts: [vite] },
  ];
}

/** Rust comes with a page that repeats the same few texts hundreds of times. */
async function rustTexts(): Promise<string> {
  const [{ stdout: root }, { stdout: version }] = await Promise.all([
    run("rustc", ["--print", "sysroot"]),
    run("rustc", ["--version"]),
  ]);
  const page = read(join(root.trim(), "share/doc/rust/COPYRIGHT-library.html"));
  const plain = (html: string) =>
    html
      .replace(/<[^>]+>/g, "")
      .replace(/&#(\d+);/g, (_, code) => String.fromCodePoint(Number(code)))
      .replaceAll("&lt;", "<").replaceAll("&gt;", ">").replaceAll("&quot;", '"').replaceAll("&amp;", "&");
  const texts = new Map<string, { number: number; text: string }>();
  const short = page
    .slice(page.indexOf("</ul>", page.indexOf("Table of Contents")))
    .replace(/<pre>([\s\S]*?)<\/pre>/g, (_, html) => {
      const body = plain(html).trim();
      const key = body.replace(/\s+/g, " ");
      if (!texts.has(key)) texts.set(key, { number: texts.size + 1, text: body });
      return `see Rust text ${texts.get(key)!.number}`;
    });
  const list = plain(short).split("\n").map((line) => line.trim()).filter((line) => line !== "");
  const bodies = [...texts.values()].map(({ number, text }) => `--- Rust text ${number} ---\n\n${text}\n`);
  return `From ${version.trim()}\n\n${list.join("\n")}\n\n${bodies.join("\n")}`;
}

function write(parts: Part[]): string {
  const line = "=".repeat(80);
  const groups = new Map<string, { text: string; names: string[] }>();
  for (const { name, texts } of parts) {
    for (const body of texts) {
      const key = body.replace(/\s+/g, " ").trim();
      if (key === "") continue;
      const group = groups.get(key) ?? { text: body.split("\n").map((row) => row.trimEnd()).join("\n").trim(), names: [] };
      if (!group.names.includes(name)) group.names.push(name);
      groups.set(key, group);
    }
  }
  return [
    "Third-party software in NobeBot",
    "",
    "NobeBot contains the software in this list. First come the names, the licenses and where",
    "to get the source code, then the texts of the licenses. The list is the same for all",
    "systems, so some of it is not in the version for yours.",
    "",
    "Written by scripts/licenses.ts. Do not edit.",
    "",
    ...parts.flatMap(({ name, license, source }) => [`- ${name}`, `  ${license}`, `  ${source}`]),
    ...[...groups.values()].flatMap(({ text, names }) => ["", line, "Text for:", ...names.map((name) => `  ${name}`), line, "", text]),
    "",
  ].join("\n");
}

const [option, ...more] = process.argv.slice(2);
if (more.length > 0 || ![undefined, "--check", "--rust"].includes(option)) {
  throw new Error("Usage: node scripts/licenses.ts [--check | --rust]");
}
if (option === "--rust") writeFileSync(join(LICENSES, "texts", RUST), await rustTexts());

const rust = new Map((await Promise.all(TARGETS.map(crates))).flat().map((part) => [part.name, part]));
const parts = [...rust.values(), ...npmPackages(), ...others()].sort((a, b) => byName(a.name.toLowerCase(), b.name.toLowerCase()));
const result = write(parts);
if (option !== "--check") {
  writeFileSync(OUTPUT, result);
  console.log(`${parts.length} parts, ${Math.round(result.length / 1024)} KB`);
} else if (read(OUTPUT) !== result) {
  console.error("src-tauri/licenses/third-party.txt is not up to date. Run: npm run licenses");
  process.exitCode = 1;
}
