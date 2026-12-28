//! What a model gets to know about a folder before a team works there: the names of the
//! files, and what is in the files that set up the project. The app reads them itself, so
//! the model needs no tools for it, and nothing with secrets leaves this module.

use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

use super::{changes, chat::reveal, secrets};
use crate::team::clean_line;

/// More would cost a lot, and would not say more about the project.
const MAX_NAMES: usize = 300;
const MAX_NAME: usize = 200;
const MAX_CONFIGS: usize = 10;
/// Nobody writes a bigger one by hand.
const MAX_SIZE: u64 = 128 * 1024;
/// How many characters of one file, and of all of them.
const MAX_TEXT: usize = 4_000;
const MAX_TEXTS: usize = 20_000;

/// They say what a project is made of. Everything else is not opened at all.
const CONFIGS: &[&str] = &[
    "package.json",
    "tsconfig.json",
    "jsconfig.json",
    "deno.json",
    "deno.jsonc",
    "cargo.toml",
    "tauri.conf.json",
    "pyproject.toml",
    "requirements.txt",
    "setup.cfg",
    "pipfile",
    "go.mod",
    "gemfile",
    "composer.json",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
    "cmakelists.txt",
    "makefile",
    "justfile",
    "pubspec.yaml",
    "mix.exs",
    "package.swift",
    "project.godot",
];
const CONFIG_ENDS: &[&str] = &[
    ".config.js",
    ".config.cjs",
    ".config.mjs",
    ".config.ts",
    ".csproj",
];

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// Those that are the least deep come first.
    pub names: Vec<String>,
    /// How many there are, because `names` may not have all of them.
    pub total: usize,
    pub configs: Vec<Config>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Config {
    pub name: String,
    pub text: String,
}

/// Looks at a folder that the user trusts. Runs nothing of the project and writes
/// nothing. May take a few seconds.
pub fn look(folder: &Path) -> Found {
    let mut paths = changes::files_in(folder);
    paths.retain(|path| !is_private(path) && !changes::is_made_by_tools(path));
    paths.sort_by_cached_key(|path| (path.components().count(), path.clone()));
    let mut configs = Vec::new();
    let mut left = MAX_TEXTS;
    for path in paths.iter().filter(|path| is_config(path)) {
        if configs.len() == MAX_CONFIGS || left == 0 {
            break;
        }
        if let Some(text) = read(folder, path) {
            let text: String = text.chars().take(MAX_TEXT.min(left)).collect();
            left -= text.chars().count();
            let name = name_of(path);
            configs.push(Config { name, text });
        }
    }
    Found {
        total: paths.len(),
        names: paths
            .iter()
            .take(MAX_NAMES)
            .map(|path| name_of(path))
            .collect(),
        configs,
    }
}

/// Not even its name is for the model. Folders with such names count as well.
fn is_private(path: &Path) -> bool {
    path.iter().any(|name| changes::is_secret(Path::new(name)))
}

fn is_config(path: &Path) -> bool {
    let Some(name) = path.file_name() else {
        return false;
    };
    let name = name.to_string_lossy().to_lowercase();
    CONFIGS.contains(&name.as_str()) || CONFIG_ENDS.iter().any(|end| name.ends_with(end))
}

/// In one line, without anything that nobody can see.
fn name_of(path: &Path) -> String {
    let parts: Vec<_> = path.iter().map(|part| part.to_string_lossy()).collect();
    secrets::redact(&clean_line(&reveal(&parts.join("/")), MAX_NAME))
}

/// Without keys and passwords. `None` if it is not a text, or not really here.
fn read(folder: &Path, path: &Path) -> Option<String> {
    let full = folder.join(path);
    if is_private(path) || !is_here(folder, path, &full) {
        return None;
    }
    let about = fs::symlink_metadata(&full).ok()?;
    if !about.is_file() || about.len() > MAX_SIZE {
        return None;
    }
    let mut bytes = Vec::new();
    // It may grow while it is read.
    let file = File::open(&full).ok()?;
    file.take(MAX_SIZE).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    // Before anything is cut, because half a key may not look like one.
    (!text.contains('\0')).then(|| secrets::redact(&text))
}

/// Whether no link on the way leads to another place.
fn is_here(folder: &Path, path: &Path, full: &Path) -> bool {
    let real = |path: &Path| path.canonicalize().ok();
    let expected: Option<PathBuf> = real(folder).map(|folder| folder.join(path));
    expected.is_some() && real(full) == expected
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::folder::tests::TempDir;

    fn write(dir: &TempDir, path: &str, text: &str) {
        let path = dir.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn names(found: &Found) -> Vec<&str> {
        found.configs.iter().map(|it| it.name.as_str()).collect()
    }

    #[test]
    fn sees_the_names_and_what_sets_up_the_project() {
        for has_git in [false, true] {
            let dir = TempDir::new();
            if has_git {
                dir.git_init();
                write(&dir, ".gitignore", "dist/\n");
                write(&dir, "dist/out.js", "");
            }
            write(
                &dir,
                "src/deep/main.ts",
                "const wish = 'not for the model';",
            );
            write(&dir, "package.json", r#"{ "name": "shop" }"#);
            write(&dir, "app/vite.config.ts", "export default {};");
            write(&dir, "node_modules/x/package.json", "{}");
            let found = look(&dir.0);
            assert_eq!(names(&found), ["package.json", "app/vite.config.ts"]);
            assert_eq!(found.configs[0].text, r#"{ "name": "shop" }"#);
            let last = found.names.last().map(String::as_str);
            assert_eq!(last, Some("src/deep/main.ts"));
            assert_eq!(found.total, found.names.len());
            assert!(!format!("{found:?}").contains("not for the model"));
            assert!(!format!("{found:?}").contains("node_modules"));
            assert!(!format!("{found:?}").contains("dist"));
        }
    }

    #[test]
    fn never_tells_a_secret() {
        for has_git in [false, true] {
            let dir = TempDir::new();
            if has_git {
                dir.git_init();
                write(&dir, ".gitignore", ".env\n");
            }
            for path in [
                ".env",
                ".env.local",
                "api/prod.env",
                ".npmrc",
                "id_rsa",
                "certs/server.key",
                "credentials.json",
                // Whatever is in such a folder.
                "secrets/package.json",
            ] {
                write(&dir, path, "TOPSECRET");
            }
            write(&dir, "notes.txt", "TOPSECRET");
            let config = r#"{ "scripts": { "go": "API_TOKEN=abc123def456 node ." },
"repository": "https://me:hunter2@example.com/x.git", "key": "sk-abcdefghijklmnopqrst" }"#;
            write(&dir, "package.json", config);
            let found = look(&dir.0);
            let all = format!("{found:?}");
            for secret in [
                "TOPSECRET",
                "abc123def456",
                "hunter2",
                "sk-abc",
                ".env",
                ".npmrc",
                "id_rsa",
                "server.key",
                "credentials",
                "secrets",
            ] {
                assert!(!all.contains(secret), "{secret}: {all}");
            }
            assert_eq!(names(&found), ["package.json"]);
            assert!(all.contains("scripts") && all.contains("notes.txt"));
        }
    }

    #[test]
    #[cfg(unix)]
    fn does_not_follow_links() {
        use std::os::unix::fs::symlink;
        let (dir, other) = (TempDir::new(), TempDir::new());
        write(&other, "package.json", "OUTSIDE");
        write(&other, "inside/go.mod", "OUTSIDE");
        symlink(other.0.join("package.json"), dir.0.join("package.json")).unwrap();
        symlink(other.0.join("inside"), dir.0.join("inside")).unwrap();
        assert_eq!(look(&dir.0).configs, []);
        // Git may still know files from before there was a link.
        assert_eq!(read(&dir.0, Path::new("inside/go.mod")), None);
        // The folder itself can be one, because the user has chosen it.
        let link = dir.0.join("project");
        symlink(&other.0, &link).unwrap();
        assert_eq!(look(&link).configs.len(), 2);
    }

    #[test]
    fn stays_small() {
        let dir = TempDir::new();
        for number in 0..MAX_NAMES + 20 {
            write(&dir, &format!("src/{number}.txt"), "");
        }
        for number in 0..MAX_CONFIGS + 5 {
            write(&dir, &format!("{number}/go.mod"), &"ż".repeat(MAX_TEXT + 9));
        }
        write(&dir, "Cargo.toml", &"x".repeat(MAX_SIZE as usize + 1));
        let found = look(&dir.0);
        assert_eq!(found.names.len(), MAX_NAMES);
        assert_eq!(found.total, MAX_NAMES + MAX_CONFIGS + 26);
        let texts = found.configs.iter().map(|it| it.text.chars().count());
        assert_eq!(texts.sum::<usize>(), MAX_TEXTS);
        assert!(!names(&found).contains(&"Cargo.toml"));
        // Nothing was changed.
        assert_eq!(look(&dir.0), found);
    }
}
