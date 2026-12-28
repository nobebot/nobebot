//! Skills from a folder on this computer. They are only read there.

use std::{
    fs, io,
    io::Read,
    path::{Path, PathBuf},
};

use super::format::{Flaw, Limits, MAIN, MAX_FILE, Package};

/// How deep to look for skills, for example in `project/.claude/skills/name`.
const DEPTH: usize = 4;
/// How many folders to look into.
const MAX_FOLDERS: usize = 2000;
/// Not a part of a skill.
const LEFT_OUT: [&str; 2] = [".git", ".DS_Store"];
/// Big, and never what somebody is looking for.
const SKIPPED: [&str; 4] = [".git", "node_modules", "target", ".venv"];

/// The folders of the skills in a folder, or the folder itself.
pub fn find(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut open = vec![(folder.to_owned(), 0)];
    let mut seen = 0;
    while let Some((folder, depth)) = open.pop() {
        seen += 1;
        if seen > MAX_FOLDERS {
            break;
        }
        if folder.join(MAIN).symlink_metadata().is_ok() {
            found.push(folder);
            continue;
        }
        if depth == DEPTH {
            continue;
        }
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if is_folder && !SKIPPED.iter().any(|name| entry.file_name() == *name) {
                open.push((entry.path(), depth + 1));
            }
        }
    }
    found.sort();
    found
}

/// Everything in the folder of a skill. Follows no links.
pub fn read(folder: &Path) -> io::Result<Result<Package, Flaw>> {
    let mut files = Vec::new();
    let mut limits = Limits::default();
    let mut open = vec![(folder.to_owned(), String::new())];
    while let Some((folder, inner)) = open.pop() {
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            let name = entry.file_name();
            if LEFT_OUT.iter().any(|left_out| name == *left_out) {
                continue;
            }
            let shown = format!("{inner}{}", name.to_string_lossy());
            let Some(name) = name.to_str() else {
                return Ok(Err(Flaw::BadName(shown)));
            };
            let path = format!("{inner}{name}");
            let about = entry.path().symlink_metadata()?;
            if about.is_symlink() {
                return Ok(Err(Flaw::Link(path)));
            }
            if about.is_dir() {
                // The limit for files would not notice folders in folders in folders.
                if open.len() > MAX_FOLDERS || path.matches('/').count() > 20 {
                    return Ok(Err(Flaw::TooMany));
                }
                open.push((entry.path(), format!("{path}/")));
                continue;
            }
            if !about.is_file() {
                return Ok(Err(Flaw::Strange(path)));
            }
            if let Err(flaw) = limits.admit(&path, about.len()) {
                return Ok(Err(flaw));
            }
            let mut bytes = Vec::new();
            // It may have grown since.
            let file = fs::File::open(entry.path())?;
            file.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
            files.push((path, bytes, is_executable(&about)));
        }
    }
    Ok(Package::new(files))
}

#[cfg(unix)]
fn is_executable(about: &fs::Metadata) -> bool {
    std::os::unix::fs::PermissionsExt::mode(&about.permissions()) & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_: &fs::Metadata) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{panel::folder::tests::TempDir, skills::format::tests::skill};

    fn write(folder: &Path, path: &str, bytes: &[u8]) {
        let file = folder.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, bytes).unwrap();
    }

    #[test]
    fn finds_the_skills_in_a_folder() {
        let temp = TempDir::new();
        write(&temp.0, ".claude/skills/a/SKILL.md", &skill("a", ""));
        write(&temp.0, ".claude/skills/a/more/SKILL.md", &skill("no", ""));
        write(&temp.0, "b/SKILL.md", &skill("b", ""));
        write(&temp.0, "node_modules/c/SKILL.md", &skill("c", ""));
        write(&temp.0, "1/2/3/4/5/SKILL.md", &skill("deep", ""));
        let expected = [".claude/skills/a", "b"].map(|name| temp.0.join(name));
        assert_eq!(find(&temp.0), expected);
        assert_eq!(find(&expected[1]), [expected[1].clone()]);
    }

    #[test]
    fn reads_everything_in_it() {
        let temp = TempDir::new();
        write(&temp.0, MAIN, &skill("a", ""));
        write(&temp.0, "scripts/deep/x.sh", b"echo");
        write(&temp.0, ".git/config", b"x");
        let package = read(&temp.0).unwrap().unwrap();
        let paths: Vec<&str> = package.files().map(|(path, _)| path).collect();
        assert_eq!(paths, [MAIN, "scripts/deep/x.sh"]);
    }

    #[cfg(unix)]
    #[test]
    fn follows_no_links() {
        use std::os::unix::fs::symlink;
        let temp = TempDir::new();
        let outside = temp.0.join("outside");
        write(&outside, "secret", b"x");
        for (name, target) in [
            ("file", outside.join("secret")),
            ("folder", outside.clone()),
        ] {
            let folder = temp.0.join(name);
            write(&folder, MAIN, &skill("a", ""));
            symlink(target, folder.join("link")).unwrap();
            assert_eq!(read(&folder).unwrap(), Err(Flaw::Link("link".into())));
        }
        let folder = temp.0.join("main");
        fs::create_dir(&folder).unwrap();
        symlink(outside.join("secret"), folder.join(MAIN)).unwrap();
        assert_eq!(read(&folder).unwrap(), Err(Flaw::Link(MAIN.into())));
    }

    #[test]
    fn refuses_big_files_before_it_reads_them() {
        let temp = TempDir::new();
        write(&temp.0, MAIN, &skill("a", ""));
        let mut options = fs::File::options();
        options.write(true).create_new(true);
        // Nobody could read so much. On Windows, that would really take the room on the disk,
        // so nobody else may open a smaller one.
        let size = if cfg!(windows) { MAX_FILE + 1 } else { 1 << 40 };
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 0);
        let big = temp.0.join("big");
        let file = options.open(&big).unwrap();
        file.set_len(size).unwrap();
        assert!(!cfg!(windows) || fs::read(&big).is_err());
        assert_eq!(read(&temp.0).unwrap(), Err(Flaw::TooBig("big".into())));
    }
}
