//! Finds out whether a shell command runs tests.
//!
//! The same rules as in plugins/opencode/src/test-command.ts, and checked
//! against the same commands. Change both together.

use std::sync::LazyLock;

use regex::Regex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestRun {
    /// The exit code of the whole command tells how the tests went.
    Conclusive,
    /// It does not, as in `npm test | tail`: that is the code of `tail`.
    Inconclusive,
}

pub fn test_run(command: &str) -> Option<TestRun> {
    let parts = split(command);
    let last = parts.iter().rposition(|part| runs_tests(&part.words))?;
    let (end, before) = parts.split_last()?;
    let hidden = before.iter().skip(last).any(|part| part.operator != "&&");
    Some(if hidden || end.operator == "&" {
        TestRun::Inconclusive
    } else {
        TestRun::Conclusive
    })
}

/// The words of every simple command, without the quotes. Good enough to
/// recognize a command, but not to be sure what it does.
pub fn simple_commands(command: &str) -> Vec<Vec<String>> {
    split(command).into_iter().map(|part| part.words).collect()
}

/// One simple command, and the operator that follows it.
struct Part {
    words: Vec<String>,
    operator: String,
}

/// Splits a command line like a shell would, as far as we need it.
fn split(command: &str) -> Vec<Part> {
    let source: Vec<char> = without_here_documents(command).chars().collect();
    let mut parts = Vec::new();
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;

    let mut i = 0;
    while i < source.len() {
        let char = source[i];
        let next = source.get(i + 1).copied();
        if let Some(open) = quote {
            if char == open {
                quote = None;
            } else if char == '\\' && open == '"' && next.is_some_and(|c| "\"\\$`".contains(c)) {
                word.extend(next);
                i += 1;
            } else {
                word.push(char);
            }
        } else if char == '\'' || char == '"' {
            quote = Some(char);
        } else if char == '\\' {
            // A line continuation, an escaped character, or a Windows path.
            if next.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.') {
                word.push(char);
            } else {
                word.extend(next.filter(|&c| c != '\n'));
                i += 1;
            }
        } else if char == '&' && (next == Some('>') || i > 0 && source[i - 1] == '>') {
            word.push(char); // Part of a redirection, such as `2>&1`.
        } else if ";|&\n".contains(char) {
            let mut operator = String::from(char);
            if next == Some(char) && char != '\n' {
                operator.push(char);
                i += 1;
            }
            end_word(&mut words, &mut word);
            end_part(&mut parts, &mut words, operator);
        } else if char.is_whitespace() || char == '(' || char == ')' {
            end_word(&mut words, &mut word);
        } else {
            word.push(char);
        }
        i += 1;
    }
    end_word(&mut words, &mut word);
    end_part(&mut parts, &mut words, String::new());
    parts
}

fn end_word(words: &mut Vec<String>, word: &mut String) {
    if !word.is_empty() {
        words.push(std::mem::take(word));
    }
}

fn end_part(parts: &mut Vec<Part>, words: &mut Vec<String>, operator: String) {
    if !words.is_empty() {
        let words = std::mem::take(words);
        parts.push(Part { words, operator });
    }
}

/// The text of a here-document is data, not commands.
fn without_here_documents(command: &str) -> String {
    static START: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"<<-?\s*['"]?(\w+)"#).unwrap());
    let mut kept = Vec::new();
    let mut lines = command.split('\n');
    while let Some(line) = lines.next() {
        kept.push(line);
        if let Some(start) = START.captures(line) {
            let mut rest = lines.clone();
            if rest.any(|line| line.trim_start_matches([' ', '\t']) == &start[1]) {
                lines = rest;
            }
        }
    }
    kept.join("\n")
}

/// Programs that do nothing but run tests.
const RUNNERS: &str = "jest vitest mocha ava tap jasmine pytest py.test tox nox nose2 phpunit pest \
    rspec ctest gotestsum ginkgo cargo-nextest bats busted";
const SUBCOMMAND_TEST: &str = "go dotnet mix swift zig flutter dart deno composer bazel bazelisk \
    stack cabal sbt rails lein playwright meson forge pnpm yarn bun turbo nx";
/// Programs that run scripts or targets named by the project.
const SCRIPT_RUNNERS: &str = "npm pnpm yarn bun deno turbo nx";
const BUILD_TOOLS: &str = "make gmake just task rake gradle gradlew mvn mvnw xcodebuild";
const CHECK_RUNS_TESTS: &str = "make gmake gradle gradlew mvn mvnw";
const INTERPRETERS: &str = "node bun deno tsx ts-node python python3 py ruby php bash sh zsh";
/// Things people put in front of the actual command.
const PREFIXES: &str = "sudo env time timeout command exec nice nohup npx bunx pnpx xvfb-run";
const PREFIX_PAIRS: [&str; 14] = [
    "npm exec",
    "npm x",
    "pnpm exec",
    "pnpm dlx",
    "yarn exec",
    "yarn dlx",
    "bun x",
    "uv run",
    "poetry run",
    "pipenv run",
    "hatch run",
    "pdm run",
    "rye run",
    "bundle exec",
];
/// Options whose value is a separate word.
const VALUE_OPTIONS: &str = "-C -F -f -w --prefix --dir --cwd --filter --workspace \
    --manifest-path --config --project --directory";

static TEST_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^((unit|integration|e2e)[-_]?)?(tests?|spec|e2e)([-_.A-Z]|$)|[-_]tests?$").unwrap()
});
static TEST_FILE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(run[-_])?tests?([-_].*)?\.\w+$|[-_.](tests?|spec)\.\w+$").unwrap()
});

fn is_in(list: &str, name: &str) -> bool {
    list.split_whitespace().any(|item| item == name)
}

fn runs_tests(words: &[String]) -> bool {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let Some((program, args)) = without_prefixes(&words).split_first() else {
        return false;
    };
    let only_talks = ["--version", "--help", "-h", "--no-run"];
    if args.iter().any(|arg| only_talks.contains(arg)) {
        return false;
    }

    let name = program_name(program);
    let name = name.as_str();
    let plain = plain_arguments(args);
    let first = plain.first().copied().unwrap_or_default();
    let second = plain.get(1).copied().unwrap_or_default();
    if is_in(RUNNERS, name) || TEST_FILE.is_match(base_name(program)) {
        return true;
    }
    let by_first_argument = match name {
        "cargo" => ["t", "test", "nextest"].contains(&first),
        "cypress" => first == "run",
        "karma" => ["start", "run"].contains(&first),
        "npm" => ["t", "tst", "test"].contains(&first),
        _ => first == "test" && is_in(SUBCOMMAND_TEST, name),
    };
    if by_first_argument {
        return true;
    }
    if is_in(SCRIPT_RUNNERS, name) {
        let runs_script = ["run", "run-script", "task"].contains(&first);
        // `npm test:unit` does not exist, but `yarn test:unit` does.
        if runs_script || name != "npm" {
            let script = if runs_script { second } else { first };
            if script.split(':').any(|part| TEST_NAME.is_match(part)) {
                return true;
            }
        }
    }
    if is_in(BUILD_TOOLS, name) {
        return plain.iter().any(|target| {
            let last = target.rsplit(':').next().unwrap_or_default();
            TEST_NAME.is_match(last)
                || is_in(CHECK_RUNS_TESTS, name) && ["check", "verify"].contains(&last)
        });
    }
    if is_in(INTERPRETERS, name) {
        let module = args.iter().skip_while(|arg| **arg != "-m").nth(1);
        return module.is_some_and(|module| is_in("pytest unittest tox nox nose2", module))
            || args.contains(&"--test")
            || ["manage.py", "artisan"].contains(&base_name(first)) && second == "test"
            || TEST_FILE.is_match(base_name(first));
    }
    false
}

fn without_prefixes<'a, 'b>(mut words: &'b [&'a str]) -> &'b [&'a str] {
    static VARIABLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\w+=").unwrap());
    while let Some(first) = words.first() {
        let name = program_name(first);
        let pair = format!("{name} {}", words.get(1).unwrap_or(&""));
        if VARIABLE.is_match(first) {
            words = &words[1..];
        } else if is_in(PREFIXES, &name) {
            words = skip_options(&words[1..]);
        } else if PREFIX_PAIRS.contains(&pair.as_str()) {
            words = skip_options(&words[2..]);
        } else {
            break;
        }
    }
    words
}

/// Skips options and numbers, as in `timeout -k 5 60s` or `nice -n 10`.
fn skip_options<'a, 'b>(words: &'b [&'a str]) -> &'b [&'a str] {
    static OPTION: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(-|\d[\d.]*[smhd]?$)").unwrap());
    let start = words.iter().position(|word| !OPTION.is_match(word));
    &words[start.unwrap_or(words.len())..]
}

/// Arguments without options, their values and toolchains like `+nightly`.
fn plain_arguments<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let is_value = |index: usize| index > 0 && is_in(VALUE_OPTIONS, args[index - 1]);
    args.iter()
        .enumerate()
        .filter(|(index, arg)| !arg.starts_with(['-', '+']) && !is_value(*index))
        .map(|(_, arg)| *arg)
        .collect()
}

fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or_default()
}

fn program_name(path: &str) -> String {
    let name = base_name(path).to_lowercase();
    [".exe", ".cmd", ".bat", ".ps1"]
        .iter()
        .find_map(|extension| name.strip_suffix(extension))
        .unwrap_or(&name)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agrees_with_the_plugin() {
        let commands: serde_json::Value = serde_json::from_str(include_str!(
            "../../../plugins/opencode/test/test-commands.json"
        ))
        .unwrap();
        for (kind, expected) in [
            ("conclusive", Some(TestRun::Conclusive)),
            ("inconclusive", Some(TestRun::Inconclusive)),
            ("other", None),
        ] {
            for command in commands[kind].as_array().unwrap() {
                let command = command.as_str().unwrap();
                assert_eq!(test_run(command), expected, "{command}");
            }
        }
    }
}
