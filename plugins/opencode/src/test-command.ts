/**
 * Finds out whether a shell command runs tests.
 *
 * The result is `conclusive` when the exit code of the whole command tells how
 * the tests went. In `npm test | tail` it does not: that is the code of `tail`.
 */
export function testRun(command: string): "conclusive" | "inconclusive" | undefined {
  const parts = split(command);
  const last = parts.findLastIndex((part) => runsTests(part.words));
  if (last < 0) return undefined;
  const hidden = parts.slice(last, -1).some((part) => part.operator !== "&&");
  return hidden || parts.at(-1)!.operator === "&" ? "inconclusive" : "conclusive";
}

/** One simple command, and the operator that follows it. */
interface Part {
  words: string[];
  operator: string;
}

/** Splits a command line like a shell would, as far as we need it. */
function split(command: string): Part[] {
  // The text of a here-document is data, not commands.
  const source = command.replace(/(<<-?\s*(['"]?)(\w+)\2[^\n]*)\n[\s\S]*?\n[ \t]*\3(?=\n|$)/g, "$1");
  const parts: Part[] = [];
  let words: string[] = [];
  let word = "";
  let quote = "";

  const endWord = () => {
    if (word) words.push(word);
    word = "";
  };
  const endPart = (operator: string) => {
    endWord();
    if (words.length > 0) parts.push({ words, operator });
    words = [];
  };

  for (let i = 0; i < source.length; i++) {
    const char = source[i]!;
    const next = source[i + 1] ?? "";
    if (quote) {
      if (char === quote) quote = "";
      else if (char === "\\" && quote === '"' && /["\\$`]/.test(next)) word += source[++i];
      else word += char;
    } else if (char === "'" || char === '"') {
      quote = char;
    } else if (char === "\\") {
      // A line continuation, an escaped character, or a Windows path.
      if (/[\w.]/.test(next)) word += char;
      else if (source[++i] !== "\n") word += next;
    } else if (char === "&" && (next === ">" || source[i - 1] === ">")) {
      word += char; // Part of a redirection, such as `2>&1`.
    } else if (/[;|&\n]/.test(char)) {
      const operator = next === char && char !== "\n" ? char + next : char;
      i += operator.length - 1;
      endPart(operator);
    } else if (/[\s()]/.test(char)) {
      endWord();
    } else {
      word += char;
    }
  }
  endPart("");
  return parts;
}

/** Programs that do nothing but run tests. */
const RUNNERS = new Set(
  ("jest vitest mocha ava tap jasmine pytest py.test tox nox nose2 phpunit pest rspec ctest " +
    "gotestsum ginkgo cargo-nextest bats busted").split(" "),
);
/** Programs that run tests when their first argument says so. */
const TEST_COMMANDS: Record<string, RegExp> = {
  cargo: /^(t|test|nextest)$/,
  cypress: /^run$/,
  karma: /^(start|run)$/,
  npm: /^(t|tst|test)$/,
};
const SUBCOMMAND_TEST = new Set(
  ("go dotnet mix swift zig flutter dart deno composer bazel bazelisk stack cabal sbt rails lein " +
    "playwright meson forge pnpm yarn bun turbo nx").split(" "),
);
/** Programs that run scripts or targets named by the project. */
const SCRIPT_RUNNERS = new Set("npm pnpm yarn bun deno turbo nx".split(" "));
const BUILD_TOOLS = new Set("make gmake just task rake gradle gradlew mvn mvnw xcodebuild".split(" "));
const CHECK_RUNS_TESTS = new Set("make gmake gradle gradlew mvn mvnw".split(" "));
const INTERPRETERS = new Set("node bun deno tsx ts-node python python3 py ruby php bash sh zsh".split(" "));

/** Things people put in front of the actual command. */
const PREFIXES = new Set("sudo env time timeout command exec nice nohup npx bunx pnpx xvfb-run".split(" "));
const PREFIX_PAIRS = new Set(
  ("npm exec,npm x,pnpm exec,pnpm dlx,yarn exec,yarn dlx,bun x,uv run,poetry run,pipenv run," +
    "hatch run,pdm run,rye run,bundle exec").split(","),
);
/** Options whose value is a separate word. */
const VALUE_OPTIONS = new Set(
  ("-C -F -f -w --prefix --dir --cwd --filter --workspace --manifest-path --config --project " +
    "--directory").split(" "),
);

const TEST_NAME = /^((unit|integration|e2e)[-_]?)?(tests?|spec|e2e)([-_.A-Z]|$)|[-_]tests?$/;
const TEST_FILE = /^(run[-_])?tests?([-_].*)?\.\w+$|[-_.](tests?|spec)\.\w+$/;

function runsTests(words: string[]): boolean {
  const [program, ...args] = withoutPrefixes(words);
  if (!program || args.some((arg) => /^(--version|--help|-h|--no-run)$/.test(arg))) return false;

  const name = programName(program);
  const [first, second] = plainArguments(args);
  if (RUNNERS.has(name) || TEST_FILE.test(baseName(program))) return true;
  if (first && TEST_COMMANDS[name]?.test(first)) return true;
  if (first === "test" && SUBCOMMAND_TEST.has(name)) return true;
  if (SCRIPT_RUNNERS.has(name)) {
    const script = /^(run|run-script|task)$/.test(first ?? "") ? second : first;
    // `npm test:unit` does not exist, but `yarn test:unit` does.
    if (script !== first || name !== "npm") {
      if (script?.split(":").some((segment) => TEST_NAME.test(segment))) return true;
    }
  }
  if (BUILD_TOOLS.has(name)) {
    return plainArguments(args).some((target) => {
      const last = target.split(":").at(-1)!;
      return TEST_NAME.test(last) || (CHECK_RUNS_TESTS.has(name) && /^(check|verify)$/.test(last));
    });
  }
  if (INTERPRETERS.has(name)) {
    const module = args[args.indexOf("-m") + 1];
    if (args.includes("-m") && /^(pytest|unittest|tox|nox|nose2)$/.test(module ?? "")) return true;
    if (args.includes("--test")) return true;
    if (/^(manage\.py|artisan)$/.test(baseName(first ?? "")) && second === "test") return true;
    return TEST_FILE.test(baseName(first ?? ""));
  }
  return false;
}

function withoutPrefixes(words: string[]): string[] {
  let rest = words;
  for (;;) {
    const name = programName(rest[0] ?? "");
    if (/^\w+=/.test(rest[0] ?? "")) {
      rest = rest.slice(1);
    } else if (PREFIXES.has(name)) {
      rest = skipOptions(rest.slice(1));
    } else if (PREFIX_PAIRS.has(`${name} ${rest[1]}`)) {
      rest = skipOptions(rest.slice(2));
    } else {
      return rest;
    }
  }
}

/** Skips options and numbers, as in `timeout -k 5 60s` or `nice -n 10`. */
function skipOptions(words: string[]): string[] {
  const start = words.findIndex((word) => !/^(-|\d[\d.]*[smhd]?$)/.test(word));
  return start < 0 ? [] : words.slice(start);
}

/** Arguments without options, their values and toolchains like `+nightly`. */
function plainArguments(args: string[]): string[] {
  return args.filter(
    (arg, index) => !/^[-+]/.test(arg) && !VALUE_OPTIONS.has(args[index - 1] ?? ""),
  );
}

function baseName(path: string): string {
  return path.split(/[\\/]/).at(-1)!;
}

function programName(path: string): string {
  return baseName(path).toLowerCase().replace(/\.(exe|cmd|bat|ps1)$/, "");
}
