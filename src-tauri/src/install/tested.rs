//! The versions that the engines were tested with, and the checksums of their
//! files. Nothing else gets installed. scripts/tested-versions.ts writes the list
//! after checking what the publishers have signed.

use std::{collections::BTreeMap, env::consts, fmt, sync::LazyLock};

use serde::Deserialize;

use crate::agent::engine::Engine;

static TESTED: LazyLock<BTreeMap<String, Tested>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("tested.json")).expect("a test reads the same file")
});

#[derive(Debug, Deserialize)]
pub struct Tested {
    version: String,
    /// By system.
    files: BTreeMap<String, File>,
    /// For those who have installed it with npm. Antigravity is not there.
    pub npm: Option<Npm>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct File {
    pub url: String,
    /// SHA-256 or SHA-512, in hexadecimal digits.
    pub hash: String,
    pub size: u64,
}

#[derive(Debug, Deserialize)]
pub struct Npm {
    pub main: Package,
    /// The program itself, by system.
    parts: BTreeMap<String, Package>,
}

#[derive(Debug, Deserialize)]
pub struct Package {
    pub name: String,
    /// The checksum, in the format of npm.
    pub integrity: String,
    pub size: u64,
}

impl Tested {
    pub fn of(engine: Engine) -> &'static Self {
        &TESTED[engine.source()]
    }

    pub fn version(&self) -> Version {
        Version::find(&self.version).expect("a test reads the same file")
    }

    /// `None` if there is no program for this computer.
    pub fn file(&self) -> Option<&File> {
        choose(&self.files, &system(), !has_avx2(), has_musl())
    }
}

impl Npm {
    /// What npm downloads here. It does not know all differences, so it takes a
    /// few programs and then chooses.
    pub fn parts(&self) -> impl Iterator<Item = &Package> {
        let system = system();
        let parts = self.parts.iter();
        parts.filter_map(move |(name, part)| name.starts_with(&system).then_some(part))
    }
}

/// Everybody has a different idea of how to call them.
fn system() -> String {
    let processor = match consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    format!("{}-{processor}", consts::OS)
}

fn choose<'a>(
    files: &'a BTreeMap<String, File>,
    system: &str,
    is_old: bool,
    is_musl: bool,
) -> Option<&'a File> {
    let libc = if is_musl { "-musl" } else { "" };
    let old = is_old.then(|| files.get(&format!("{system}-baseline{libc}")));
    old.flatten()
        .or_else(|| files.get(&format!("{system}{libc}")))
}

/// Some programs have a version of their own for processors without it.
pub fn has_avx2() -> bool {
    #[cfg(target_arch = "x86_64")]
    return is_x86_feature_detected!("avx2");
    #[cfg(not(target_arch = "x86_64"))]
    true
}

/// Alpine and others. Programs for the usual library do not start there.
pub fn has_musl() -> bool {
    ["x86_64", "aarch64"]
        .iter()
        .any(|arch| std::path::Path::new(&format!("/lib/libc.musl-{arch}.so.1")).exists())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub [u32; 3]);

impl Version {
    /// Reads what programs print, such as `opencode v2.6.7`.
    pub fn find(text: &str) -> Option<Self> {
        text.split_whitespace().find_map(|word| {
            let word = word.strip_prefix('v').unwrap_or(word);
            let mut parts = word.splitn(3, '.');
            let first = parts.next()?.parse().ok()?;
            let second = parts.next()?.parse().ok()?;
            let last = parts.next()?;
            let end = last.find(|c: char| !c.is_ascii_digit());
            let last = last[..end.unwrap_or(last.len())].parse().ok()?;
            Some(Self([first, second, last]))
        })
    }

    pub fn major(self) -> u32 {
        self.0[0]
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_engine_has_a_tested_version() {
        for engine in Engine::ALL {
            let tested = Tested::of(engine);
            assert_eq!(tested.version().to_string(), tested.version);
            if engine == Engine::Codex {
                // The app does not install it.
                assert!(tested.files.is_empty() && tested.npm.is_none());
                continue;
            }
            for system in ["linux", "macos", "windows"] {
                for processor in ["x64", "arm64"] {
                    let system = format!("{system}-{processor}");
                    let file = choose(&tested.files, &system, false, false).unwrap();
                    assert!(file.url.starts_with("https://"), "{}", file.url);
                    assert!(matches!(file.hash.len(), 64 | 128) && file.size > 0);
                    assert!(file.hash.bytes().all(|b| b.is_ascii_hexdigit()));
                }
            }
        }
    }

    #[test]
    fn takes_the_file_for_this_computer() {
        let url = |engine, is_old, is_musl| {
            let files = &Tested::of(engine).files;
            choose(files, "linux-x64", is_old, is_musl).map(|file| file.url.as_str())
        };
        let ends = |url: Option<&str>, end| assert!(url.unwrap().contains(end), "{url:?}");
        ends(url(Engine::OpenCode, true, false), "x64-baseline-2");
        ends(url(Engine::OpenCode, true, true), "x64-baseline-musl-2");
        ends(url(Engine::OpenCode, false, true), "x64-musl-2");
        // It has only one for all processors.
        ends(url(Engine::Claude, true, false), "linux-x64/");
        // It does not work there.
        assert_eq!(url(Engine::Antigravity, false, true), None);
    }

    #[test]
    fn reads_versions() {
        let read = |text| Version::find(text).map(|version| version.to_string());
        for (text, version) in [
            ("opencode v2.6.7\n", "2.6.7"),
            ("2.1.357 (Claude Code)", "2.1.357"),
            ("1.6.3", "1.6.3"),
            ("0.0.0-beta-19507", "0.0.0"),
        ] {
            assert_eq!(read(text).as_deref(), Some(version));
        }
        for text in ["", "Usage: agy", "2.6", "a.b.c", "1.2.x"] {
            assert_eq!(read(text), None, "{text}");
        }
        assert!(Version::find("2.10.0") > Version::find("2.9.9"));
    }
}
