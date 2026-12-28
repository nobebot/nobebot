//! Skills from a public repository on GitHub. This only downloads: there is no account, no
//! git and nothing that runs. The app asks what the branches point to, and gets the archive
//! of exactly one commit.

use std::{
    cell::Cell,
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tar::EntryType;
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig},
};

use super::{
    Problem,
    format::{Flaw, Limits, MAIN, MAX_FILE, Package, is_license, read_about},
};

/// How long a server may say nothing.
const SILENCE: Duration = Duration::from_secs(20);
/// The list of branches. Big projects have many.
const MAX_REFS: u64 = 32 << 20;
const MAX_ARCHIVE: u64 = 200 << 20;
/// A small archive can become very big.
const MAX_UNPACKED: u64 = if cfg!(test) { 16 << 20 } else { 2 << 30 };
const MAX_ENTRIES: usize = 200_000;
/// What an archive says about one entry, such as a long name. It is read into memory.
const MAX_HEADERS: u64 = 64 << 10;
/// All names that have to be kept, in bytes.
const MAX_NAMES: usize = if cfg!(test) { 1 << 20 } else { 32 << 20 };
const MAX_SKILLS: usize = 500;
const MAX_LICENSE: u64 = 128 << 10;

/// What the user has pasted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub repo: Repo,
    /// What comes after `/tree/`: a branch, which can have slashes in it, and a folder.
    inside: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repo {
    pub owner: String,
    pub name: String,
}

/// Which version of a repository.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    /// A branch or a tag. `None` for the one that the repository shows first. If the user
    /// has chosen a commit, it is the commit.
    #[serde(default)]
    pub reference: Option<String>,
    pub commit: String,
}

impl Link {
    pub fn read(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.split(['?', '#']).next()?;
        let path = match text.split_once("://") {
            Some(("https" | "http", rest)) => {
                let (host, path) = rest.split_once('/')?;
                let host = host.to_lowercase();
                matches!(&*host, "github.com" | "www.github.com").then_some(path)?
            }
            Some(_) => return None,
            None => ["git@github.com:", "www.github.com/", "github.com/"]
                .iter()
                .find_map(|start| text.strip_prefix(start))
                .unwrap_or(text),
        };
        let mut parts = path.split('/').filter(|part| !part.is_empty());
        let (owner, name) = (parts.next()?, parts.next()?);
        let name = name.strip_suffix(".git").unwrap_or(name);
        let is_fine = |name: &str, more: &str, max| {
            let is_fine = |char: char| char.is_ascii_alphanumeric() || more.contains(char);
            name.len() <= max && name.chars().all(is_fine) && !matches!(name, "" | "." | "..")
        };
        if !is_fine(owner, "-", 39) || !is_fine(name, "-_.", 100) {
            return None;
        }
        let kind = parts.next();
        let mut inside: Vec<String> = parts.map(decode).collect::<Option<_>>()?;
        match kind {
            None => {}
            Some("tree" | "commit") if !inside.is_empty() => {}
            Some("blob") if inside.len() > 1 => {
                inside.pop();
            }
            _ => return None,
        }
        Some(Self {
            repo: Repo {
                owner: owner.to_owned(),
                name: name.to_owned(),
            },
            inside,
        })
    }

    /// Which version and which folder it is about.
    pub fn resolve(&self, refs: &Refs) -> Result<(Version, String), Problem> {
        if self.inside.is_empty() {
            return Ok((refs.version(None)?, String::new()));
        }
        // The longest name that exists, because there cannot be one inside of another.
        for end in (1..=self.inside.len()).rev() {
            let name = self.inside[..end].join("/");
            let version = refs.version(Some(&name));
            if let Ok(version) = version {
                return Ok((version, self.inside[end..].join("/")));
            }
        }
        Err(Problem::NotFound)
    }
}

/// From `a%20b` to `a b`.
fn decode(text: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        if byte == b'%' {
            let code = [rest.next()?, rest.next()?];
            let code = std::str::from_utf8(&code).ok()?;
            bytes.push(u8::from_str_radix(code, 16).ok()?);
        } else {
            bytes.push(byte);
        }
    }
    String::from_utf8(bytes).ok()
}

fn is_commit(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// What the branches and tags of a repository point to.
#[derive(Debug, Default)]
pub struct Refs(BTreeMap<String, String>);

impl Refs {
    /// In the form in which git gets them: every line begins with its length.
    fn read(mut bytes: &[u8]) -> Option<Self> {
        let mut refs = BTreeMap::new();
        while !bytes.is_empty() {
            let length = std::str::from_utf8(bytes.get(..4)?).ok()?;
            let length = usize::from_str_radix(length, 16).ok()?;
            if length < 4 {
                bytes = &bytes[4..];
                continue;
            }
            let line = std::str::from_utf8(bytes.get(4..length)?).ok()?;
            bytes = &bytes[length..];
            // The first one also says what the server can do.
            let line = line.split('\0').next()?.trim_end();
            if let Some((commit, name)) = line.split_once(' ')
                && is_commit(commit)
            {
                // A tag can be an object of its own, and then the commit comes after it.
                let name = name.strip_suffix("^{}").unwrap_or(name);
                refs.insert(name.to_owned(), commit.to_owned());
            }
        }
        Some(Self(refs))
    }

    pub fn version(&self, reference: Option<&str>) -> Result<Version, Problem> {
        let commit = match reference {
            None => self.0.get("HEAD").cloned(),
            Some(name) => ["refs/heads/", "refs/tags/"]
                .iter()
                .find_map(|start| self.0.get(&format!("{start}{name}")).cloned())
                .or_else(|| is_commit(name).then(|| name.to_lowercase())),
        };
        Ok(Version {
            reference: reference.map(str::to_owned),
            commit: commit.ok_or(Problem::NotFound)?,
        })
    }
}

/// Where GitHub is.
pub struct GitHub {
    pages: String,
    archives: String,
    agent: Agent,
}

impl GitHub {
    pub fn new() -> Self {
        // Only for trying out the app without the network.
        #[cfg(debug_assertions)]
        if let Ok(place) = std::env::var("NOBEBOT_TEST_GITHUB") {
            return Self::at(&place, &place, false);
        }
        Self::at("https://github.com", "https://codeload.github.com", true)
    }

    fn at(pages: &str, archives: &str, is_secure: bool) -> Self {
        let tls = TlsConfig::builder()
            // What the system trusts, because companies may have their own.
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let agent = Agent::config_builder()
            .https_only(is_secure)
            // Nobody sends us to another place.
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_resolve(Some(SILENCE))
            .timeout_connect(Some(SILENCE))
            .timeout_recv_response(Some(SILENCE))
            .timeout_per_read(Some(SILENCE))
            .tls_config(tls)
            .build()
            .into();
        Self {
            pages: pages.to_owned(),
            archives: archives.to_owned(),
            agent,
        }
    }

    fn open(&self, address: &str) -> Result<impl Read + use<>, Problem> {
        let no_connection = |error: &dyn std::fmt::Display| {
            eprintln!("could not ask GitHub: {error}");
            Problem::NoConnection
        };
        let answer = self.agent.get(address).call();
        let answer = answer.map_err(|error| no_connection(&error))?;
        match answer.status().as_u16() {
            200 => Ok(answer.into_body().into_reader()),
            300..=399 => Err(Problem::Moved),
            // It does not tell private repositories from those that do not exist.
            401 | 404 => Err(Problem::NotFound),
            _ => Err(no_connection(&answer.status())),
        }
    }

    pub fn refs(&self, repo: &Repo) -> Result<Refs, Problem> {
        let Repo { owner, name } = repo;
        let address = format!(
            "{}/{owner}/{name}.git/info/refs?service=git-upload-pack",
            self.pages
        );
        let mut answer = Vec::new();
        let read = self.open(&address)?.take(MAX_REFS).read_to_end(&mut answer);
        read.map_err(|_| Problem::NoConnection)?;
        Refs::read(&answer).ok_or(Problem::NoConnection)
    }

    /// Puts the archive of a commit into a file in this folder.
    pub fn download(
        &self,
        repo: &Repo,
        commit: &str,
        folder: &Path,
        cancelled: &AtomicBool,
    ) -> Result<Archive, Problem> {
        let Repo { owner, name } = repo;
        let address = format!("{}/{owner}/{name}/tar.gz/{commit}", self.archives);
        let mut content = self.open(&address)?;
        let mut random = [0; 8];
        getrandom::fill(&mut random).map_err(|_| Problem::Failed)?;
        let path = folder.join(format!("{DOWNLOAD}{:016x}", u64::from_le_bytes(random)));
        // Deletes the file whatever happens.
        let archive = Archive { path };
        let mut file = fs::File::create_new(&archive.path)?;
        let mut buffer = vec![0; 1 << 16];
        let mut size = 0;
        loop {
            if cancelled.load(Ordering::Relaxed) {
                return Err(Problem::Cancelled);
            }
            let read = content.read(&mut buffer);
            let read = read.map_err(|_| Problem::NoConnection)?;
            if read == 0 {
                break;
            }
            size += read as u64;
            if size > MAX_ARCHIVE {
                return Err(Problem::TooBig);
            }
            file.write_all(&buffer[..read])?;
        }
        Ok(archive)
    }
}

/// How the names of downloaded files begin.
pub const DOWNLOAD: &str = "download-";

/// A repository as it was at one commit. Deleted when nobody needs it any more.
#[derive(Debug)]
pub struct Archive {
    path: PathBuf,
}

impl Drop for Archive {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// What there is in a repository.
#[derive(Debug, Default)]
pub struct Contents {
    pub skills: Vec<Found>,
    /// The license of all of it.
    pub license: Option<String>,
}

/// A skill in a repository or in a folder, before the user has looked at it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Found {
    /// Its folder. Empty if it is the repository itself.
    pub path: String,
    pub name: String,
    pub description: String,
    /// Why it cannot be added.
    pub flaw: Option<Flaw>,
}

/// Stops an archive that has more to say about an entry than anybody needs.
struct Metered<'a, R> {
    content: R,
    /// How much may be read until the next entry has to be there.
    left: &'a Cell<u64>,
}

impl<R: Read> Read for Metered<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let left = self.left.get();
        if left == 0 && !buffer.is_empty() {
            return Err(io::Error::other("the archive says too much about an entry"));
        }
        let read = (&mut self.content).take(left).read(buffer)?;
        self.left.set(left - read as u64);
        Ok(read)
    }
}

impl Archive {
    /// Calls `see` with everything in it, by its path in the repository, until that
    /// returns false.
    fn walk(
        &self,
        mut see: impl FnMut(&str, EntryType, u64, bool, &mut dyn Read) -> io::Result<bool>,
    ) -> Result<(), Problem> {
        let file = io::BufReader::new(fs::File::open(&self.path)?);
        let unpacked = flate2::read::GzDecoder::new(file).take(MAX_UNPACKED);
        let left = Cell::new(MAX_HEADERS);
        let mut archive = tar::Archive::new(Metered {
            content: unpacked,
            left: &left,
        });
        for (count, entry) in archive.entries()?.enumerate() {
            let mut entry = entry.map_err(|_| Problem::TooBig)?;
            if count > MAX_ENTRIES {
                return Err(Problem::TooBig);
            }
            // Its content, and then what comes before the next one.
            left.set(entry.size().saturating_add(MAX_HEADERS));
            let kind = entry.header().entry_type();
            if matches!(kind, EntryType::XGlobalHeader | EntryType::XHeader) {
                continue;
            }
            let path = entry.path_bytes().into_owned();
            // Whatever is no text stays recognizable, and is refused by its name.
            let path = String::from_utf8_lossy(&path).into_owned();
            // Everything is in a folder with the name of the commit.
            let Some((_, path)) = path.split_once('/') else {
                continue;
            };
            let (size, mode) = (entry.size(), entry.header().mode().unwrap_or_default());
            if !see(path, kind, size, mode & 0o111 != 0, &mut entry)? {
                break;
            }
        }
        Ok(())
    }

    /// Finds the skills in a folder of the repository.
    pub fn look(&self, inside: &str) -> Result<Contents, Problem> {
        let mut entries: Vec<(String, EntryType, u64)> = Vec::new();
        let mut mains: BTreeMap<String, Result<(String, String), Flaw>> = BTreeMap::new();
        let mut license = None;
        let mut names = 0;
        self.walk(|path, kind, size, _, content| {
            if kind.is_dir() {
                return Ok(true);
            }
            let is_near = folder_in(path, inside).is_some();
            let is_open = is_near && mains.len() < MAX_SKILLS;
            if let Some(folder) = main_in(path).filter(|_| is_open) {
                let main = if kind.is_file() && size <= MAX_FILE {
                    let mut bytes = Vec::new();
                    content.take(MAX_FILE).read_to_end(&mut bytes)?;
                    // Hundreds of whole files would be too much to keep.
                    read_about(&bytes).map(|about| (about.name, about.description))
                } else if kind.is_file() {
                    Err(Flaw::TooBig(MAIN.into()))
                } else {
                    Err(Flaw::Link(MAIN.into()))
                };
                mains.insert(folder.to_owned(), main);
            }
            if is_license(path) && kind.is_file() && size <= MAX_LICENSE && license.is_none() {
                let mut text = Vec::new();
                content.take(MAX_LICENSE).read_to_end(&mut text)?;
                license = String::from_utf8(text).ok();
            }
            if is_near {
                names += path.len();
                entries.push((path.to_owned(), kind, size));
            }
            Ok(names <= MAX_NAMES)
        })?;
        if names > MAX_NAMES {
            return Err(Problem::TooBig);
        }
        let skills = mains.into_iter().map(|(folder, about)| {
            let mut limits = Limits::default();
            let files = entries
                .iter()
                .filter_map(|(path, kind, size)| Some((folder_in(path, &folder)?, kind, size)));
            let flaw = files
                .map(|(path, kind, size)| {
                    check(path, *kind).and_then(|()| limits.admit(path, *size))
                })
                .find_map(Result::err);
            let ((name, description), flaw) = match about {
                Ok(about) => (about, flaw),
                Err(problem) => (Default::default(), Some(problem)),
            };
            Found {
                path: folder,
                name,
                description,
                flaw,
            }
        });
        Ok(Contents {
            skills: skills.collect(),
            license,
        })
    }

    /// Everything in the folder of one skill.
    pub fn read(&self, folder: &str) -> Result<Package, Problem> {
        let mut files = Vec::new();
        let mut limits = Limits::default();
        let mut flaw = None;
        self.walk(|path, kind, size, is_executable, content| {
            let Some(path) = folder_in(path, folder).filter(|_| !kind.is_dir()) else {
                return Ok(true);
            };
            flaw = check(path, kind)
                .and_then(|()| limits.admit(path, size))
                .err();
            if flaw.is_some() {
                return Ok(false);
            }
            let mut bytes = Vec::new();
            content.take(MAX_FILE).read_to_end(&mut bytes)?;
            files.push((path.to_owned(), bytes, is_executable));
            Ok(true)
        })?;
        let package = flaw.map_or_else(|| Package::new(files), Err);
        package.map_err(Problem::Flawed)
    }
}

fn check(path: &str, kind: EntryType) -> Result<(), Flaw> {
    if kind.is_symlink() || kind.is_hard_link() {
        Err(Flaw::Link(path.to_owned()))
    } else if kind.is_file() {
        Ok(())
    } else {
        Err(Flaw::Strange(path.to_owned()))
    }
}

/// The path inside of a folder. All of it if the folder is the repository.
fn folder_in<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    if folder.is_empty() {
        return Some(path);
    }
    path.strip_prefix(folder)?.strip_prefix('/')
}

/// The folder of a skill, if this is its `SKILL.md`.
fn main_in(path: &str) -> Option<&str> {
    if path == MAIN {
        return Some("");
    }
    path.strip_suffix(MAIN)?.strip_suffix('/')
}

#[cfg(test)]
pub mod tests {
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
        sync::{Arc, Mutex},
        thread,
    };

    use super::*;
    use crate::{panel::folder::tests::TempDir, skills::format::tests::skill};

    const COMMIT: &str = "1111111111111111111111111111111111111111";
    const OTHER: &str = "2222222222222222222222222222222222222222";

    enum Entry<'a> {
        File(&'a [u8]),
        Script(&'a [u8]),
        Link(&'a str),
        Hard(&'a str),
        Pipe,
    }

    /// As GitHub makes them.
    fn archive(entries: &[(&str, Entry)]) -> Vec<u8> {
        let gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut archive = tar::Builder::new(gzip);
        for (path, entry) in entries {
            let mut header = tar::Header::new_gnu();
            let (kind, content, mode) = match entry {
                Entry::File(bytes) => (EntryType::Regular, *bytes, 0o644),
                Entry::Script(bytes) => (EntryType::Regular, *bytes, 0o755),
                Entry::Link(_) => (EntryType::Symlink, &b""[..], 0o777),
                Entry::Hard(_) => (EntryType::Link, &b""[..], 0o644),
                Entry::Pipe => (EntryType::Fifo, &b""[..], 0o644),
            };
            if let Entry::Link(target) | Entry::Hard(target) = entry {
                header.set_link_name_literal(target).unwrap();
            }
            header.set_entry_type(kind);
            header.set_size(content.len() as u64);
            header.set_mode(mode);
            // The library itself would refuse some of the names in the tests.
            let name = format!("repo-1111/{path}");
            header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
            header.set_cksum();
            archive.append(&header, content).unwrap();
        }
        archive.into_inner().unwrap().finish().unwrap()
    }

    fn put(temp: &TempDir, entries: &[(&str, Entry)]) -> Archive {
        let path = temp.0.join("archive");
        fs::write(&path, archive(entries)).unwrap();
        Archive { path }
    }

    fn line(text: &str) -> String {
        format!("{:04x}{text}\n", text.len() + 5)
    }

    fn refs() -> String {
        [
            line("# service=git-upload-pack"),
            "0000".into(),
            line(&format!("{COMMIT} HEAD\0symref=HEAD:refs/heads/main")),
            line(&format!("{OTHER} refs/heads/feature/x")),
            line(&format!("{COMMIT} refs/heads/main")),
            line(&format!("{COMMIT} refs/tags/v1")),
            line(&format!("{OTHER} refs/tags/v1^{{}}")),
            "0000".into(),
        ]
        .concat()
    }

    /// Answers with what is there for a path, and remembers what was asked.
    pub fn server(answers: Vec<(String, u16, Vec<u8>)>) -> (GitHub, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let place = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::<Mutex<Vec<String>>>::default();
        let seen = asked.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream);
                let mut request = String::new();
                while !request.ends_with("\r\n\r\n") {
                    if reader.read_line(&mut request).unwrap_or(0) == 0 {
                        break;
                    }
                }
                let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
                seen.lock().unwrap().push(request);
                let answer = answers.iter().find(|(known, ..)| path.starts_with(known));
                let (status, body) = answer.map_or((404, &[][..]), |(_, code, body)| (*code, body));
                let head = format!(
                    "HTTP/1.1 {status} X\r\nLocation: http://127.0.0.1:1/\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let mut stream = reader.into_inner();
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body);
            }
        });
        (GitHub::at(&place, &place, false), asked)
    }

    #[test]
    fn reads_links() {
        let read = |text: &str| {
            let link = Link::read(text)?;
            let Repo { owner, name } = link.repo;
            Some(format!("{owner} {name} {}", link.inside.join("/")))
        };
        for (text, expected) in [
            ("https://github.com/a/b", "a b "),
            (" github.com/a/b.git ", "a b "),
            ("git@github.com:a/b.git", "a b "),
            ("a/b.c_d", "a b.c_d "),
            (
                "https://github.com/a/b/tree/main/x/y%20z?tab=readme#top",
                "a b main/x/y z",
            ),
            ("https://github.com/a/b/blob/main/x/SKILL.md", "a b main/x"),
        ] {
            assert_eq!(read(text).as_deref(), Some(expected), "{text}");
        }
        for text in [
            "",
            "a",
            "https://example.com/a/b",
            "https://github.com.evil.org/a/b",
            "https://github.com/a",
            "a/..",
            "../b",
            "a b/c",
            "ftp://github.com/a/b",
            "https://github.com/a/b/issues",
            "https://github.com/a/b/tree",
            "a/b?/../c/%zz/x@y:1/tree",
        ] {
            let link = read(text);
            assert!(link.is_none() || text.contains('?'), "{text} {link:?}");
        }
    }

    #[test]
    fn finds_the_commit_that_a_link_is_about() {
        let refs = Refs::read(refs().as_bytes()).unwrap();
        let resolve = |text: &str| {
            let (version, folder) = Link::read(text)?.resolve(&refs).ok()?;
            Some((version.reference, version.commit, folder))
        };
        let named = |name: &str, commit: &str, folder: &str| {
            Some((Some(name.to_owned()), commit.to_owned(), folder.to_owned()))
        };
        assert_eq!(resolve("a/b"), Some((None, COMMIT.into(), String::new())));
        let tree = |inside: &str| resolve(&format!("https://github.com/a/b/tree/{inside}"));
        assert_eq!(tree("main/x/y"), named("main", COMMIT, "x/y"));
        assert_eq!(tree("feature/x/y"), named("feature/x", OTHER, "y"));
        assert_eq!(tree("v1"), named("v1", OTHER, ""));
        assert_eq!(tree(&format!("{OTHER}/y")), named(OTHER, OTHER, "y"));
        assert_eq!(tree("feature/y"), None);
        assert!(Refs::read(b"<!doctype html>").is_none());
    }

    #[test]
    fn finds_skills_and_says_what_is_wrong_with_them() {
        let temp = TempDir::new();
        let (tea, coffee) = (skill("tea", "Boil."), skill("coffee", ""));
        let archive = put(
            &temp,
            &[
                ("LICENSE", Entry::File(b"MIT License")),
                ("README.md", Entry::File(b"x")),
                ("skills/tea/SKILL.md", Entry::File(&tea)),
                ("skills/tea/run", Entry::Script(b"echo")),
                ("skills/coffee/SKILL.md", Entry::File(&coffee)),
                ("skills/coffee/link", Entry::Link("/etc/passwd")),
                ("skills/hard/SKILL.md", Entry::File(&coffee)),
                ("skills/hard/link", Entry::Hard("repo-1111/README.md")),
                ("skills/out/SKILL.md", Entry::File(&coffee)),
                ("skills/out/../../../evil", Entry::File(b"x")),
                ("skills/pipe/SKILL.md", Entry::File(&coffee)),
                ("skills/pipe/p", Entry::Pipe),
                ("skills/what/SKILL.md", Entry::File(b"no top")),
                ("skills/tea-2/other.md", Entry::File(b"x")),
            ],
        );
        let contents = archive.look("").unwrap();
        assert_eq!(contents.license.as_deref(), Some("MIT License"));
        let found = contents.skills.iter();
        let found: Vec<_> = found
            .map(|it| (&*it.path, &*it.name, it.flaw.clone()))
            .collect();
        assert_eq!(
            found,
            [
                ("skills/coffee", "coffee", Some(Flaw::Link("link".into()))),
                ("skills/hard", "coffee", Some(Flaw::Link("link".into()))),
                (
                    "skills/out",
                    "coffee",
                    Some(Flaw::Outside("../../../evil".into()))
                ),
                ("skills/pipe", "coffee", Some(Flaw::Strange("p".into()))),
                ("skills/tea", "tea", None),
                ("skills/what", "", Some(Flaw::NoName)),
            ]
        );
        assert_eq!(archive.look("skills/tea").unwrap().skills.len(), 1);
        assert_eq!(archive.look("skills/te").unwrap().skills.len(), 0);

        let package = archive.read("skills/tea").unwrap();
        let files: Vec<_> = package
            .files()
            .map(|(path, file)| (path, file.kind))
            .collect();
        use crate::skills::format::Kind;
        assert_eq!(files, [(MAIN, Kind::Text), ("run", Kind::Script)]);
        for (folder, flaw) in [
            ("skills/coffee", Flaw::Link("link".into())),
            ("skills/out", Flaw::Outside("../../../evil".into())),
            ("nowhere", Flaw::NoMain),
        ] {
            assert_eq!(archive.read(folder), Err(Problem::Flawed(flaw)));
        }
        let path = archive.path.clone();
        drop(archive);
        assert!(!path.exists());
    }

    #[test]
    fn a_whole_repository_can_be_a_skill() {
        let temp = TempDir::new();
        let main = skill("tea", "");
        let big = vec![b'a'; MAX_FILE as usize + 1];
        let archive = put(
            &temp,
            &[(MAIN, Entry::File(&main)), ("a/b", Entry::File(b"x"))],
        );
        assert_eq!(archive.look("").unwrap().skills[0].path, "");
        assert_eq!(archive.read("").unwrap().files().count(), 2);
        let archive = put(
            &temp,
            &[(MAIN, Entry::File(&main)), ("big", Entry::File(&big))],
        );
        let flaw = Flaw::TooBig("big".into());
        assert_eq!(archive.look("").unwrap().skills[0].flaw, Some(flaw.clone()));
        assert_eq!(archive.read(""), Err(Problem::Flawed(flaw)));
    }

    /// An archive with names that are too long for the usual place.
    fn put_long(temp: &TempDir, names: &[String]) -> Archive {
        let gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut archive = tar::Builder::new(gzip);
        for name in names {
            let mut header = tar::Header::new_gnu();
            header.set_size(0);
            archive.append_data(&mut header, name, &b""[..]).unwrap();
        }
        let path = temp.0.join("archive");
        fs::write(&path, archive.into_inner().unwrap().finish().unwrap()).unwrap();
        Archive { path }
    }

    #[test]
    fn stops_while_it_unpacks() {
        let temp = TempDir::new();
        let too_big = |archive: Archive| {
            assert_eq!(archive.look("").unwrap_err(), Problem::TooBig);
            assert_eq!(archive.read("x"), Err(Problem::TooBig));
        };
        let zeros = vec![0; MAX_UNPACKED as usize];
        let archive = put(
            &temp,
            &[("a", Entry::File(&zeros)), (MAIN, Entry::File(b"x"))],
        );
        assert!(fs::metadata(&archive.path).unwrap().len() < 1 << 20);
        too_big(archive);

        // Only the name of a file, which the library would read into memory.
        let long = |length: u64| format!("repo-1111/{}", "a/".repeat(length as usize / 2));
        too_big(put_long(&temp, &[long(MAX_HEADERS * 2)]));
        let fine = put_long(&temp, &[long(MAX_HEADERS / 2)]);
        assert_eq!(fine.look("").unwrap().skills, []);

        // Every single one is fine.
        let count = MAX_NAMES as u64 / (MAX_HEADERS / 2) + 1;
        let many = put_long(&temp, &vec![long(MAX_HEADERS / 2); count as usize]);
        assert_eq!(many.look("").unwrap_err(), Problem::TooBig);
    }

    #[test]
    fn stops_looking_after_enough_skills() {
        let temp = TempDir::new();
        let main = skill("tea", "");
        let paths: Vec<_> = (0..MAX_SKILLS + 5)
            .map(|index| format!("s/{index:04}/{MAIN}"))
            .collect();
        let entries = paths.iter().map(|path| (&**path, Entry::File(&main)));
        let skills = put(&temp, &entries.collect::<Vec<_>>()).look("").unwrap();
        let last = skills.skills.last().unwrap();
        assert_eq!(skills.skills.len(), MAX_SKILLS);
        assert_eq!((&*last.path, &last.flaw), ("s/0499", &None));
    }

    #[test]
    fn asks_for_exactly_one_commit_and_goes_nowhere_else() {
        let temp = TempDir::new();
        let main = skill("tea", "");
        let (github, asked) = server(vec![
            ("/a/b.git/info/refs".into(), 200, refs().into_bytes()),
            (
                format!("/a/b/tar.gz/{COMMIT}"),
                200,
                archive(&[(MAIN, Entry::File(&main))]),
            ),
            ("/a/moved.git".into(), 301, Vec::new()),
            ("/a/private.git".into(), 401, Vec::new()),
            ("/a/limit.git".into(), 429, Vec::new()),
        ]);
        let repo = |name: &str| Repo {
            owner: "a".into(),
            name: name.into(),
        };
        let version = github.refs(&repo("b")).unwrap().version(None).unwrap();
        let go_on = AtomicBool::new(false);
        let archive = github.download(&repo("b"), &version.commit, &temp.0, &go_on);
        assert_eq!(archive.unwrap().look("").unwrap().skills.len(), 1);
        for (name, problem) in [
            ("moved", Problem::Moved),
            ("private", Problem::NotFound),
            ("gone", Problem::NotFound),
            ("limit", Problem::NoConnection),
        ] {
            assert_eq!(github.refs(&repo(name)).unwrap_err(), problem);
        }
        let stop = AtomicBool::new(true);
        let stopped = github.download(&repo("b"), COMMIT, &temp.0, &stop);
        assert_eq!(stopped.unwrap_err(), Problem::Cancelled);
        assert_eq!(
            fs::read_dir(&temp.0).unwrap().count(),
            0,
            "nothing is left behind"
        );
        let asked = asked.lock().unwrap().join("\n").to_lowercase();
        assert!(
            !asked.contains("authorization") && !asked.contains("cookie"),
            "{asked}"
        );
    }
}
