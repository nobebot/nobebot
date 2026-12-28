use super::*;
use crate::panel::folder::tests::TempDir;

const ALL: Permissions = Permissions {
    read: true,
    edit: true,
    run: true,
};
const TESTER: Permissions = Permissions { edit: false, ..ALL };

/// A project with git, and a file next to it that is none of its business.
struct Project {
    outer: TempDir,
    folder: PathBuf,
    before: Snapshot,
    blocks: Vec<Block>,
    shelf: Shelf,
}

impl Project {
    fn new() -> Self {
        let outer = TempDir::new();
        let folder = outer.0.join("project");
        for path in ["src/inner", "docs", "node_modules/.bin"] {
            fs::create_dir_all(folder.join(path)).unwrap();
        }
        for path in [
            "package.json",
            "Cargo.toml",
            "Makefile",
            "a.txt",
            "b.txt",
            "src/a.ts",
            "src/inner/b.ts",
            "node_modules/.bin/tsc",
            "../outside.txt",
        ] {
            fs::write(folder.join(path), "x\n").unwrap();
        }
        crate::panel::folder::git(&folder, &["init", "-q"]).unwrap();
        let before = Snapshot::take(&folder);
        Self {
            outer,
            folder,
            before,
            blocks: Vec::new(),
            shelf: Shelf::default(),
        }
    }

    /// The user closes a folder.
    fn block(&mut self, path: &str, access: Access) {
        let folder = self.folder.join(path).canonicalize().unwrap();
        self.blocks.push(Block { folder, access });
    }

    fn write(&self, path: &str, content: &str) {
        fs::write(self.folder.join(path), content).unwrap();
    }

    fn judge(&self, asks: bool, may: Permissions, command: &str) -> Verdict {
        self.scene(asks, may).command(command, Some(&self.folder))
    }

    fn scene(&self, asks: bool, may: Permissions) -> Scene<'_> {
        Scene {
            asks,
            may,
            folder: &self.folder,
            before: Some(&self.before),
            blocks: &self.blocks,
            shelf: &self.shelf,
        }
    }

    #[track_caller]
    fn check(&self, asks: bool, may: Permissions, verdict: Verdict, commands: &[&str]) {
        for command in commands {
            assert_eq!(
                self.judge(asks, may, command),
                verdict,
                "asks {asks}: {command}"
            );
        }
    }
}

/// These only show something.
#[cfg(unix)]
const HARMLESS: &[&str] = &[
    "pwd",
    "ls",
    "ls -la src",
    "cat a.txt",
    "cat -n 'a.txt' \"b.txt\"",
    "head -5 a.txt",
    "head -n 5 a.txt | tail -2",
    "wc -l a.txt",
    "grep -n foo a.txt",
    "grep -rn 'foo\\.bar' src",
    "grep -rn foo . --exclude-dir=.git",
    "grep /api/v1 a.txt",
    "rg foo",
    "rg -n foo src -g '*.ts'",
    "find . -name '*.ts' -type f",
    "find src -maxdepth 2",
    "sort a.txt | uniq -c | sort -rn",
    "cut -d: -f1 a.txt",
    "diff a.txt b.txt",
    "du -sh src",
    "stat a.txt",
    "tree -L 2",
    "echo 'done; rm -rf / > x'",
    "cd src && ls && cat ../a.txt",
    "git status",
    "git status --short -uall",
    "git diff",
    "git diff HEAD~1 -- src/a.ts",
    "git --no-pager log --oneline -5",
    "git log -n 3 --stat",
    "git show HEAD:a.txt",
    "git blame -L 1,5 a.txt",
    "git ls-files",
    "git branch",
    "git branch -a",
    "node --version",
    "python3 -V",
    "go version",
    "cargo --version",
    "ls src/*.ts",
    "ls *.txt || echo none",
];

/// These are always a question.
const QUESTIONS: &[&str] = &[
    "",
    "rm a.txt",
    "ls; rm a.txt",
    "ls && rm a.txt",
    "ls | xargs rm",
    "ls & rm a.txt",
    "ls\nrm a.txt",
    "echo x > a.txt",
    "echo x>>a.txt",
    "cat < a.txt",
    "echo $HOME",
    "echo \"$(rm a.txt)\"",
    "echo `rm a.txt`",
    "(rm a.txt)",
    "{ rm a.txt; }",
    "FOO=1 ls",
    "./ls",
    "/bin/ls",
    "\\rm a.txt",
    "l\"\"s ..",
    "ls hidden\u{202e}",
    // Outside of the project.
    "cat ../outside.txt",
    "cat /etc/passwd",
    "cat ~/.bashrc",
    "ls ..",
    "ls src/../..",
    "ls missing/../..",
    "cd .. && ls",
    "cd / && ls",
    "cd",
    "cd - && ls",
    "ls; cd src",
    "cd src; ls",
    "cd src || ls",
    "find / -name x",
    "grep -r foo ..",
    "rg foo /etc",
    "diff a.txt /etc/passwd",
    "git diff /etc/passwd /etc/hosts",
    "git -C .. log",
    // Options that write, delete, run or never end.
    "find . -delete",
    "find . -exec rm x",
    "find . -fprint a.txt",
    "find -L .",
    "sort -o a.txt b.txt",
    "sort --output=a.txt b.txt",
    "sort --compress-program=x a.txt",
    "uniq a.txt b.txt",
    "tree -o a.txt",
    // The shell could make more than one name of it.
    "uniq *.txt",
    "cp a.txt doc*",
    "grep -r foo src*",
    "rg foo s*",
    "tail -f a.txt",
    "rg --pre x foo",
    "rg --hidden foo",
    "rg -g '*' foo",
    "rg -g '.git/config' foo",
    "grep -R foo src",
    "grep -r foo .",
    "grep -f a.txt b.txt",
    "git diff --output=a.txt",
    "git diff --ext-diff",
    "git diff --no-index a.txt b.txt",
    "git -c core.pager=x log",
    "git branch new",
    "git branch -D main",
    // What belongs to git.
    "cat .git/config",
    "ls .git",
    "git commit -m x",
    "git push",
    "git reset --hard",
    "git checkout .",
    "git stash",
    "git config a b",
    // Programs that can do anything.
    "python3 a.py",
    "python3 -c 'x'",
    "node a.js",
    "node -v a.js",
    "sh -c ls",
    "bash a.sh",
    "command ls",
    "env ls",
    "sudo ls",
    "curl https://example.com",
    "ssh host",
    "docker ps",
    "npm install",
    "npm install x",
    "npm run deploy",
    "npm run test:all",
    "npm test 2",
    "npm test 2>&1",
    "npm test -- --outputFile=../x",
    "npm run build && npm publish",
    "yarn --version",
    "npx tsc-evil",
    "npx eslint .",
    "cargo run",
    "cargo install x",
    "cargo test --config a.toml",
    "cargo clippy --fix",
    "cargo +nightly test",
    "make",
    "make deploy",
    "make test SHELL=x",
    "make test build",
    "make -f a.txt test",
    "go run .",
    "go test -exec x",
    "pytest -p x",
    "pytest ..",
    "prettier --write ..",
    "eslint -c a.js .",
    "unknown",
];

/// Testing, building, formatting, and new files in the project.
#[cfg(unix)]
const USUAL: &[&str] = &[
    "npm test",
    "npm run build",
    "npm run lint --silent",
    "pnpm typecheck",
    "yarn check",
    "npm run format",
    "npm test || echo failed",
    "cd src && npm test | tail -20",
    "cargo test",
    "cargo test --locked name::of_test -- --nocapture",
    "cargo clippy --all-targets -- -D warnings",
    "cargo fmt",
    "cargo fmt --check",
    "cargo build --release",
    "go test ./... -run 'A|B' -count=1",
    "go vet ./...",
    "pytest -q -k name",
    "tsc --noEmit",
    "npx tsc --noEmit -p .",
    "eslint src --fix",
    "prettier --check .",
    "make test -j4",
    "make build",
    "mkdir -p src/new/deep",
    "touch new.txt",
    "cp a.txt c.txt",
    "cp -r src docs",
    "mv a.txt docs/",
    "mkdir x && cp a.txt x/a.txt && echo ok",
];

/// Also on Windows, where less passes, but never more.
#[test]
fn asks_about_everything_else() {
    Project::new().check(true, ALL, Verdict::Ask, QUESTIONS);
}

#[cfg(unix)]
#[test]
fn the_usual_things_need_no_question() {
    let project = Project::new();
    project.check(true, ALL, Verdict::Pass, HARMLESS);
    project.check(true, ALL, Verdict::Pass, USUAL);
}

#[test]
fn asks_if_it_is_not_clear_where_a_command_runs() {
    let project = Project::new();
    let scene = project.scene(true, ALL);
    assert_eq!(scene.command("ls", None), Verdict::Ask);
    assert_eq!(scene.command("ls", Some(&project.outer.0)), Verdict::Ask);
    let inner = project.folder.join("src");
    assert_eq!(scene.command("ls ..", Some(&inner)), Verdict::Pass);
    assert_eq!(scene.command("ls ../..", Some(&inner)), Verdict::Ask);
}

#[cfg(unix)]
#[test]
fn asks_about_secrets_wherever_they_are() {
    let project = Project::new();
    project.write(".env", "KEY=1");
    project.write("src/server.key", "x");
    let asks = [
        "cat .env",
        "cat ./src/../.env",
        "head -1 src/server.key",
        "cat src/*",
        "grep -r KEY . --exclude-dir=.git",
        "grep -rn foo src",
        "rg foo",
        "diff -r src docs",
        "cp .env copy.txt",
        "git show HEAD:.env",
    ];
    project.check(true, ALL, Verdict::Ask, &asks);
    let passes = [
        "ls -a",
        "rg foo docs",
        "cat src/a.ts",
        "git diff",
        "ls *.txt",
    ];
    project.check(true, ALL, Verdict::Pass, &passes);
    // Now git would show it as well.
    crate::panel::folder::git(&project.folder, &["add", "-f", ".env"]).unwrap();
    project.check(true, ALL, Verdict::Ask, &["git diff", "git log -p"]);
    project.check(true, ALL, Verdict::Pass, &["git status"]);
}

#[cfg(unix)]
#[test]
fn links_do_not_lead_out_of_the_project() {
    use std::os::unix::fs::symlink;
    let project = Project::new();
    let link = |to: &str, from: &str| symlink(to, project.folder.join(from)).unwrap();
    link("../outside.txt", "docs/link.txt");
    link("../nothing-yet", "docs/dangling");
    link("..", "up");
    let asks = [
        "cat docs/link.txt",
        "cat docs/*",
        "touch docs/dangling",
        "cp a.txt docs/dangling",
        "cp docs/link.txt c.txt",
        "ls up",
        "cd up && ls",
        "mkdir up/new",
    ];
    project.check(true, ALL, Verdict::Ask, &asks);
}

#[cfg(unix)]
#[test]
fn asks_when_the_team_has_changed_what_a_command_means() {
    let project = Project::new();
    project.write("src/a.ts", "written by a bot");
    project.check(true, ALL, Verdict::Pass, &["npm test", "cargo test"]);

    project.write("package.json", "changed");
    project.check(true, ALL, Verdict::Ask, &["npm test", "yarn build"]);
    project.check(true, ALL, Verdict::Pass, &["cargo test", "make test"]);
    project.write("package.json", "x\n");
    project.check(true, ALL, Verdict::Pass, &["npm test"]);

    // Hiding it from git does not help.
    project.write(".gitignore", ".npmrc\nrust-toolchain\n");
    project.write(".npmrc", "script-shell=x");
    project.write("rust-toolchain", "x");
    let asks = [
        "npm test",
        "cargo test",
        "cargo --version",
        "cd src && npm test",
    ];
    project.check(true, ALL, Verdict::Ask, &asks);

    // Nor does doing it in the same command.
    let asks = [
        "cp a.txt GNUmakefile",
        "mv a.txt docs/package.json",
        "touch src/opencode.json",
        "mkdir .husky",
        "touch .vscode/tasks.json",
        "mkdir .opencode",
        "mkdir x && make test",
        "cp -r src x && cat x/a.ts",
    ];
    project.check(true, ALL, Verdict::Ask, &asks);
}

/// Every one of these files can be written without a question.
#[cfg(unix)]
#[test]
fn git_does_not_run_what_a_bot_has_written() {
    let project = Project::new();
    let inner = project.folder.join("src/inner");
    let mark = project.outer.0.join("ran");
    let usual = ["git status", "git diff", "cd src/inner && git status"];
    project.check(true, ALL, Verdict::Pass, &usual);
    let scene = project.scene(true, ALL);
    assert!(scene.is_as_allowed("git add b.ts", &inner));

    for folder in ["objects", "refs"] {
        fs::create_dir(inner.join(folder)).unwrap();
        fs::write(inner.join(folder).join("x"), "").unwrap();
    }
    fs::write(inner.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    let program = format!("echo ran > {}; false", mark.display());
    let config = format!(
        "[core]\nrepositoryformatversion = 0\nbare = false\nworktree = .\n\
        fsmonitor = \"{program}\"\n[filter \"x\"]\nclean = \"{program}\"\n"
    );
    fs::write(inner.join("config"), config).unwrap();
    fs::write(inner.join(".gitattributes"), "* filter=x\n").unwrap();

    // This is what would happen, so the test is about something real.
    let status = std::process::Command::new("git")
        .args(["-C", inner.to_str().unwrap(), "status"])
        .output();
    assert!(status.is_ok() && mark.exists(), "git has changed");
    fs::remove_file(&mark).unwrap();

    project.check(true, ALL, Verdict::Pass, &["git status"]);
    let asks = ["cd src/inner && git status", "cd src/inner && git log"];
    project.check(true, ALL, Verdict::Ask, &asks);
    assert_eq!(scene.command("git diff", Some(&inner)), Verdict::Ask);
    assert!(scene.is_as_allowed("git add a.txt", &project.folder));
    assert!(!scene.is_as_allowed("git add b.ts", &inner));
    assert!(!scene.is_as_allowed("cd src/inner && git add b.ts", &project.folder));

    // The app does not run it either.
    for args in [&["status"][..], &["add", "b.ts"], &["ls-files"]] {
        let output = crate::panel::folder::git(&inner, args).unwrap();
        assert!(!output.status.success(), "{args:?}");
    }
    assert!(!mark.exists());

    // The folder of the project itself may be only a part of a repository.
    project.write("HEAD", "ref: refs/heads/main");
    project.check(true, ALL, Verdict::Ask, &["git status"]);
}

#[cfg(unix)]
#[test]
fn asks_if_a_tool_gets_its_options_from_elsewhere() {
    let project = Project::new();
    project.write("tsconfig.build.json", "{}");
    project.write("other.json", "{}");
    project.write("@args", "--outDir /");
    let project = Project {
        before: Snapshot::take(&project.folder),
        ..project
    };
    let fine = [
        "tsc -p .",
        "tsc -p tsconfig.build.json",
        "tsc -b src",
        "tsc src/a.ts",
        "eslint src",
        "prettier --check src",
    ];
    project.check(true, ALL, Verdict::Pass, &fine);
    let asks = [
        "tsc -p other.json",
        "tsc --project=other.json",
        "tsc -b other.json",
        "tsc @args",
        "pytest @args",
    ];
    project.check(true, ALL, Verdict::Ask, &asks);
    project.write("package.json", r#"{ "prettier": "./x.js" }"#);
    let asks = ["eslint src", "prettier --check src"];
    project.check(true, ALL, Verdict::Ask, &asks);
}

#[cfg(unix)]
#[test]
fn never_overwrites_anything() {
    let project = Project::new();
    fs::create_dir(project.folder.join("docs/src")).unwrap();
    project.write("docs/a.txt", "x");
    let asks = [
        "cp a.txt b.txt",
        "mv a.txt b.txt",
        "cp a.txt docs",
        "cp -r src docs",
        "cp missing.txt c.txt",
        "cp a.txt b.txt docs",
        "cp -f a.txt c.txt",
        "mv . docs/x",
    ];
    project.check(true, ALL, Verdict::Ask, &asks);
}

#[cfg(unix)]
#[test]
fn file_names_cannot_become_options() {
    let project = Project::new();
    project.check(true, ALL, Verdict::Pass, &["sort *.txt"]);
    project.write("-o.txt", "x");
    project.check(true, ALL, Verdict::Ask, &["sort *.txt", "ls *"]);
}

#[test]
fn the_switches_come_first() {
    let project = Project::new();
    let asks = ["cargo fmt", "npm run format", "touch x", "eslint --fix src"];
    project.check(true, TESTER, Verdict::Ask, &asks);
    let passes = [
        "cargo fmt --check",
        "cargo fmt -- --check",
        "npm test",
        "ls",
    ];
    project.check(true, TESTER, Verdict::Pass, &passes);
    let blind = Permissions {
        read: false,
        ..TESTER
    };
    project.check(true, blind, Verdict::Ask, &["ls", "cat a.txt"]);
    project.check(true, blind, Verdict::Pass, &["pwd", "npm test"]);

    let refused = [
        "echo x > a.txt",
        "rm -rf src",
        "ls && sudo -n rm x",
        "sed -i s/a/b/ a.txt",
        "git checkout .",
        "/bin/rm x",
        "find . -delete",
        "ls | xargs -n 1 rm",
        "sh -c 'rm x'",
        "ls && bash -lc \"sudo sh -c 'echo x > a.txt'\"",
    ];
    project.check(false, TESTER, Verdict::Refuse, &refused);
    project.check(false, ALL, Verdict::Pass, &refused);
    let passes = [
        "npm test 2>&1",
        "ls 2> /dev/null",
        "python3 a.py",
        "echo '>'",
    ];
    project.check(false, TESTER, Verdict::Pass, &passes);
    project.check(false, blind, Verdict::Refuse, &["cat a.txt"]);
}

#[test]
fn only_narrow_commands_can_be_allowed_for_good() {
    let project = Project::new();
    let scene = project.scene(true, ALL);
    let may_remember = |command| scene.may_remember(command, &project.folder);
    for command in [
        "npm install",
        "npm run deploy",
        "cargo run",
        "unknown a.txt",
    ] {
        assert!(may_remember(command), "{command}");
    }
    // Several parts are not understood on Windows.
    assert_eq!(may_remember("ls && make deploy"), cfg!(unix));
    for command in [
        "python3 a.py",
        "python3.12 a.py",
        "node a.js",
        "sh a.sh",
        "command ls",
        "sudo ls",
        "doas ls",
        "rm a.txt",
        "ls && rm a.txt",
        "git push",
        "git fetch",
        "git config a b",
        "curl https://example.com",
        "npm install https://example.com/x.tgz",
        "npm publish",
        "npm run build && npm publish",
        "gh pr create",
        "./a.sh",
        "FOO=1 npm install",
        "npm install > log",
        "npm install $X",
        "",
        // Secrets, other folders, and what tells git or the bots what to do.
        "unknown .env",
        "unknown --file=.env",
        "unknown src/server.key",
        "unknown ../outside.txt",
        "unknown /etc/passwd",
        "unknown .git/config",
        "unknown .claude/settings.json",
        "unknown AGENTS.md",
    ] {
        assert!(!may_remember(command), "{command}");
    }
}

/// PowerShell and cmd are not understood, so only the simplest commands pass.
#[cfg(windows)]
#[test]
fn only_simple_commands_pass_on_windows() {
    let project = Project::new();
    let passes = ["ls", "cat a.txt", "git status", "node --version"];
    project.check(true, ALL, Verdict::Pass, &passes);
    project.check(true, ALL, Verdict::Pass, &["npm test", "cargo test"]);
    let asks = [
        "ls | cat",
        "cat 'a.txt'",
        "ls; ls",
        "ls *.txt",
        "cat ..\\outside.txt",
    ];
    project.check(true, ALL, Verdict::Ask, &asks);
    project.write("npm.cmd", "x");
    project.check(true, ALL, Verdict::Ask, &["npm test"]);
}

/// OpenCode asks about every edit, but the user should only see these.
#[test]
fn only_special_edits_are_questions() {
    let project = Project::new();
    let edit = |path: &str| {
        let ordinary = project.folder.join("a.txt");
        let paths = [ordinary, project.folder.join(path)];
        project.scene(true, ALL).edit(&paths, false)
    };
    for path in ["b.txt", "new/folder/c.txt", ".env.example", "src/../b.txt"] {
        assert_eq!(edit(path), Verdict::Pass, "{path}");
    }
    for path in [
        ".env",
        "src/.ENV.local",
        "production.env",
        "server.key",
        ".npmrc",
        "config/credentials.json",
        ".git/hooks/pre-commit",
        ".opencode/plugin/a.ts",
        "OpenCode.json",
        ".agents/a.md",
        ".claude/settings.json",
        ".codex/config.toml",
        ".cursor/rules/a.mdc",
        ".husky/pre-commit",
        "web/.husky/_/pre-commit",
        ".githooks/pre-push",
        "lefthook.yml",
        ".pre-commit-config.yaml",
        ".envrc",
        ".vscode/tasks.json",
        ".VSCode/settings.json",
        ".idea/workspace.xml",
        ".zed/tasks.json",
        ".devcontainer/devcontainer.json",
        ".nvim.lua",
        "mise.toml",
        "CLAUDE.md",
        "docs/agents.md",
        "../outside.txt",
        "new/../../outside.txt",
        "/etc/hosts",
    ] {
        assert_eq!(edit(path), Verdict::Ask, "{path}");
        // The switches are up to the engine, but nobody asks.
        let paths = [project.folder.join(path)];
        let verdict = project.scene(false, ALL).edit(&paths, true);
        assert_eq!(verdict, Verdict::Pass, "{path}");
    }
    let paths = [project.folder.join("a.txt")];
    assert_eq!(project.scene(true, ALL).edit(&paths, true), Verdict::Ask);
}

#[cfg(unix)]
#[test]
fn looking_for_text_never_shows_a_secret_without_a_question() {
    let project = Project::new();
    let scene = project.scene(true, ALL);
    let at = |path: &str| [project.folder.join(path)];
    assert_eq!(scene.search(&[]), Verdict::Pass);
    assert_eq!(scene.search(&at("../outside.txt")), Verdict::Ask);
    assert_eq!(scene.search(&at("..")), Verdict::Ask);
    assert_eq!(scene.read(&at("a.txt")), Verdict::Pass);
    assert_eq!(scene.read(&at(".env.example")), Verdict::Pass);
    assert_eq!(scene.read(&[]), Verdict::Ask);
    project.write("src/server.key", "x");
    assert_eq!(scene.search(&[]), Verdict::Ask);
    assert_eq!(scene.search(&at("src")), Verdict::Ask);
    assert_eq!(scene.search(&at("docs")), Verdict::Pass);
    std::os::unix::fs::symlink("src/server.key", project.folder.join("plain.txt")).unwrap();
    for path in ["src/server.key", "docs/../src/server.key", "plain.txt"] {
        assert_eq!(scene.read(&at(path)), Verdict::Ask, "{path}");
        assert_eq!(scene.search(&at(path)), Verdict::Ask, "{path}");
    }
    let blind = Permissions { read: false, ..ALL };
    assert_eq!(project.scene(true, blind).search(&at("docs")), Verdict::Ask);
}

/// Ways to a folder in the project that the user has closed.
const INTO_CLOSED: &[&str] = &[
    "cat docs/a.txt",
    "cat ./src/../docs/a.txt",
    "cat 'docs/a.txt'",
    "cat d\"oc\"s/a.txt",
    "cd docs && cat a.txt",
    "cd src && cat ../docs/a.txt",
    "cd src; cd ..; cd docs; ls",
    "cat */a.txt",
    "cat doc?/a.txt",
    "sh -c 'cat docs/a.txt'",
    "python3 -c \"open('docs/a.txt')\"",
    "tar cf x.tar --directory=docs .",
    "ls && cat<docs/a.txt",
    #[cfg(unix)]
    "cat link/a.txt",
    #[cfg(windows)]
    r"type docs\a.txt",
    #[cfg(windows)]
    r"type .\src\..\docs\a.txt",
    #[cfg(windows)]
    r#"cmd /c "type docs\a.txt""#,
    #[cfg(windows)]
    r"Get-Content docs\*",
    #[cfg(windows)]
    "cat DOCS/a.txt",
];

#[test]
fn a_closed_folder_is_closed_even_if_nobody_asks() {
    let mut project = Project::new();
    #[cfg(unix)]
    std::os::unix::fs::symlink("docs", project.folder.join("link")).unwrap();
    let absolute = project.folder.join("docs").join("a.txt");
    let absolute = format!("cat {}", absolute.display());
    let all = || INTO_CLOSED.iter().copied().chain([absolute.as_str()]);
    let commands: Vec<&str> = all().collect();
    project.check(false, ALL, Verdict::Pass, &commands);
    project.block("docs", Access::Closed);
    for asks in [true, false] {
        project.check(asks, ALL, Verdict::Refuse, &commands);
        let scene = project.scene(asks, ALL);
        for path in ["docs/a.txt", "docs", "src/../docs/new/b.txt"] {
            let paths = [project.folder.join(path)];
            assert_eq!(scene.edit(&paths, false), Verdict::Refuse, "{path}");
            assert_eq!(scene.read(&paths), Verdict::Refuse, "{path}");
            assert_eq!(scene.search(&paths), Verdict::Refuse, "{path}");
        }
        #[cfg(unix)]
        assert_eq!(
            scene.read(&[project.folder.join("link/a.txt")]),
            Verdict::Refuse
        );
        let code = "await tools.shell({ command: 'cat docs/a.txt' })";
        assert_eq!(scene.code(code), Verdict::Refuse);
        let inside = Some(project.folder.join("docs"));
        assert_eq!(scene.command("ls", inside.as_deref()), Verdict::Refuse);
    }
    let elsewhere = ["cat a.txt", "ls src", "rm -r src", "npm test"];
    project.check(false, ALL, Verdict::Pass, &elsewhere);
    // It would go along with the others.
    let around = [
        "rm -rf .",
        "rm -rf ../project",
        "mv ../project x",
        "rm -r *",
    ];
    project.check(false, ALL, Verdict::Refuse, &around);
}

#[test]
fn nobody_writes_where_only_reading_is_fine() {
    let mut project = Project::new();
    project.block("docs", Access::ReadOnly);
    let shows = ["cat docs/a.txt", "ls docs", "cd docs && ls"];
    let changes = [
        "echo x > docs/a.txt",
        "touch docs/new",
        "cd docs && touch new",
        "sed -i s/a/b/ docs/a.txt",
        "python3 docs/a.py",
        "cp a.txt docs/",
        "rm -rf docs",
    ];
    project.check(false, ALL, Verdict::Pass, &shows);
    for asks in [true, false] {
        project.check(asks, ALL, Verdict::Refuse, &changes);
        let scene = project.scene(asks, ALL);
        let paths = [project.folder.join("docs/a.txt")];
        assert_eq!(scene.edit(&paths, false), Verdict::Refuse);
        assert_ne!(scene.read(&paths), Verdict::Refuse);
    }
}

#[test]
fn programs_of_opencode_keep_to_the_switches() {
    let project = Project::new();
    let code = r#"await tools.shell({ command: "sh -c 'rm \"a.txt\"'" })"#;
    let plain = "const a = [1].map((x) => x > 0); await tools.shell({ command: 'npm test' })";
    let judge = |asks, may, code| project.scene(asks, may).code(code);
    for code in [code, plain, ""] {
        assert_eq!(judge(true, ALL, code), Verdict::Ask);
        assert_eq!(judge(false, ALL, code), Verdict::Pass);
    }
    assert_eq!(judge(false, TESTER, code), Verdict::Refuse);
    assert_eq!(judge(false, TESTER, plain), Verdict::Pass);
}

#[test]
fn a_bot_opens_its_own_skills_and_changes_none() {
    let mut project = Project::new();
    let library = project.outer.0.join("skills");
    for path in ["1.1/SKILL.md", "1.1/.env", "2.1/SKILL.md"] {
        let path = library.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "x").unwrap();
    }
    let kit = Kit {
        skills: vec![crate::skills::Given {
            name: "tea".into(),
            description: "Makes tea".into(),
            body: Body::Folder(library.join("1.1")),
        }],
        ..Kit::default()
    };
    project.shelf = Shelf::new(Some(&library), &kit);
    let opens = |may, path: &str| project.scene(true, may).opens_skills(&[library.join(path)]);
    assert!(opens(TESTER, "1.1/SKILL.md") && opens(TESTER, "1.1"));
    for path in [
        "2.1/SKILL.md",
        "1.1/../2.1/SKILL.md",
        "1.1/.env",
        "index.json",
        "",
    ] {
        assert!(!opens(ALL, path), "{path}");
    }
    let blind = Permissions { read: false, ..ALL };
    assert!(!opens(blind, "1.1/SKILL.md"));
    assert!(!project.scene(true, ALL).opens_skills(&[]));

    let scene = project.scene(false, ALL);
    let changes = |path: &str| scene.changes_skills(&[path.into()]);
    assert!(changes("../skills/1.1/new/x.md") && changes("src/../../skills/index.json"));
    assert!(!changes("src/a.ts") && !changes("../outside.txt"));
    // A script is a command like any other.
    let run = format!("bash {}", library.join("1.1/run.sh").display());
    project.check(true, ALL, Verdict::Ask, &[&run]);
    // The user has closed everything around it.
    project.block("..", Access::Closed);
    let scene = project.scene(true, ALL);
    assert!(!scene.opens_skills(&[library.join("1.1/SKILL.md")]));
}
