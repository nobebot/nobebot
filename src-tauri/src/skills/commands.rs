//! The screen with the skills, from the side of the app.
//!
//! What the user wants to add waits in a draft. It gets installed exactly as they have seen
//! it, because nobody reads the source a second time.

use std::{
    collections::BTreeMap,
    io::ErrorKind,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
};

use serde::{Deserialize, Serialize};
use tauri::State;

use super::{
    Library, License, MAX_TEXTS, Problem, Reach, Skill, SkillId, Source, folder,
    format::{FileNote, Flaw, Kind, MAIN, Package},
    github::{Archive, Found, GitHub, Link, Repo, Version},
    reach,
};
use crate::{
    panel::{
        Panel,
        browse::folder_at,
        changes::{Diff, LineKind, compare_versions},
        folder::display,
        reveal,
    },
    settings::Settings,
    team::{Bot, BotId, TeamId},
};

/// How much of a file the panel shows.
const MAX_SHOWN: usize = 200_000;

/// Matches `Skill` in src/panel/view.ts.
#[derive(Serialize)]
pub struct SkillView {
    id: SkillId,
    name: String,
    description: String,
    source: SourceView,
    license: License,
    files: Vec<FileNote>,
    is_edited: bool,
    /// Somebody has changed the files, so no bot gets it.
    is_changed: bool,
    /// Only those that exist.
    bots: Vec<UserView>,
}

#[derive(Serialize)]
struct UserView {
    bot: BotId,
    reach: Reach,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum SourceView {
    Own,
    Folder {
        path: String,
    },
    GitHub {
        repo: String,
        reference: Option<String>,
        commit: String,
        path: String,
    },
}

impl From<&Source> for SourceView {
    fn from(source: &Source) -> Self {
        match source {
            Source::Own => Self::Own,
            Source::Folder { path } => Self::Folder {
                path: display(path),
            },
            Source::GitHub {
                repo,
                version,
                path,
            } => Self::GitHub {
                repo: format!("{}/{}", repo.owner, repo.name),
                reference: version.reference.clone(),
                commit: version.commit.clone(),
                path: path.clone(),
            },
        }
    }
}

/// What the user is about to add, or an update.
struct Draft {
    id: u32,
    origin: Origin,
    /// Those that the user has seen. Nothing else can be installed.
    seen: BTreeMap<String, Package>,
    /// For an update, the skill as it was when the user has asked.
    old: Option<Skill>,
}

enum Origin {
    Folder(PathBuf),
    GitHub {
        archive: Archive,
        repo: Repo,
        version: Version,
        license: Option<String>,
    },
}

impl Origin {
    fn read(&self, path: &str) -> Result<Package, Problem> {
        match self {
            Self::Folder(folder) => match folder::read(&folder.join(path)) {
                // The folder is gone, and the skill with it.
                Err(error) if error.kind() == ErrorKind::NotFound => Err(Flaw::NoMain.into()),
                package => Ok(package??),
            },
            Self::GitHub { archive, .. } => archive.read(path),
        }
    }

    fn source(&self, path: &str) -> Source {
        match self {
            Self::Folder(folder) => Source::Folder {
                path: if path.is_empty() {
                    folder.clone()
                } else {
                    folder.join(path)
                },
            },
            Self::GitHub { repo, version, .. } => Source::GitHub {
                repo: repo.clone(),
                version: version.clone(),
                path: path.to_owned(),
            },
        }
    }

    fn license(&self, package: &Package) -> License {
        let of_all = match self {
            Self::Folder(_) => None,
            Self::GitHub { license, .. } => license.as_deref(),
        };
        License {
            name: package.about().ok().and_then(|about| about.license),
            text: package.license().or(of_all).map(reveal),
        }
    }
}

/// Only one at a time, because there is only one window for it.
#[derive(Default)]
pub struct Drafts {
    current: Mutex<Option<Draft>>,
    last: AtomicU32,
    /// Ends a download.
    cancelled: Mutex<Arc<AtomicBool>>,
}

impl Drafts {
    /// From here on, nobody waits for an earlier one.
    fn begin(&self) -> Arc<AtomicBool> {
        let new = Arc::<AtomicBool>::default();
        let old = std::mem::replace(&mut *self.cancelled.lock().unwrap(), new.clone());
        old.store(true, Ordering::Relaxed);
        *self.get() = None;
        new
    }

    fn get(&self) -> MutexGuard<'_, Option<Draft>> {
        self.current.lock().unwrap()
    }

    fn keep(
        &self,
        origin: Origin,
        old: Option<Skill>,
        cancelled: &AtomicBool,
    ) -> Result<u32, Problem> {
        let mut current = self.get();
        if cancelled.load(Ordering::Relaxed) {
            return Err(Problem::Cancelled);
        }
        let id = self.last.fetch_add(1, Ordering::Relaxed) + 1;
        *current = Some(Draft {
            id,
            origin,
            seen: BTreeMap::new(),
            old,
        });
        Ok(id)
    }

    fn with<T>(
        &self,
        id: u32,
        work: impl FnOnce(&mut Draft) -> Result<T, Problem>,
    ) -> Result<T, Problem> {
        let mut current = self.get();
        let draft = current.as_mut().filter(|draft| draft.id == id);
        work(draft.ok_or(Problem::Outdated)?)
    }
}

impl Draft {
    fn see(&mut self, path: &str) -> Result<&Package, Problem> {
        if !self.seen.contains_key(path) {
            let package = self.origin.read(path)?;
            self.seen.insert(path.to_owned(), package);
        }
        Ok(&self.seen[path])
    }
}

/// Matches `Library` in src/panel/view.ts.
#[derive(Serialize)]
pub struct LibraryView {
    skills: Vec<SkillView>,
    /// Everybody who could use them.
    teams: Vec<TeamView>,
}

#[derive(Serialize)]
struct TeamView {
    id: TeamId,
    name: String,
    bots: Vec<Bot>,
}

#[tauri::command(async)]
pub fn skills(panel: State<'_, Panel>, settings: State<'_, Settings>) -> LibraryView {
    let teams: Vec<TeamView> = {
        let values = settings.get();
        let teams = values.teams.iter().map(|team| TeamView {
            id: team.id,
            name: team.name.clone(),
            bots: team.bots.clone(),
        });
        teams.collect()
    };
    let bots: Vec<Bot> = teams.iter().flat_map(|team| team.bots.clone()).collect();
    LibraryView {
        skills: view(&panel.library(), &bots),
        teams,
    }
}

fn view(library: &Library, bots: &[Bot]) -> Vec<SkillView> {
    let skills = library.index().skills.clone();
    // A bot gets its texts in this order, as long as there is room.
    let mut rooms: BTreeMap<u32, usize> = BTreeMap::new();
    let views = skills.into_iter().map(|skill| {
        let package = library.read(&skill);
        let users = skill.bots.iter().filter_map(|id| {
            let bot = bots.iter().find(|bot| bot.id == *id)?;
            let room = rooms.entry(id.0).or_insert(MAX_TEXTS);
            let reach = match &package {
                Ok(package) => reach(bot, package, room),
                Err(_) => Reach::Nothing,
            };
            Some(UserView { bot: *id, reach })
        });
        SkillView {
            id: skill.id,
            bots: users.collect(),
            is_changed: package.is_err(),
            name: reveal(&skill.name),
            description: reveal(&skill.description),
            source: SourceView::from(&skill.source),
            // The user has to see what they would agree to.
            files: match (&package, library.read_as_it_is(&skill)) {
                (Err(_), Ok(package)) => package.notes(),
                _ => skill.files,
            },
            license: skill.license,
            is_edited: skill.is_edited,
        }
    });
    views.collect()
}

/// Matches `SkillText` in src/panel/view.ts.
#[derive(Serialize)]
pub struct TextView {
    /// `None` if nobody could read it.
    text: Option<String>,
    is_cut: bool,
}

/// With everything that hides in it.
fn show(package: &Package, path: &str) -> Result<TextView, Problem> {
    let file = package.get(path).ok_or(Problem::Outdated)?;
    let text = (file.kind != Kind::Binary).then(|| String::from_utf8_lossy(&file.bytes));
    let is_cut = text
        .as_ref()
        .is_some_and(|text| text.chars().count() > MAX_SHOWN);
    Ok(TextView {
        text: text.map(|text| reveal(&text.chars().take(MAX_SHOWN).collect::<String>())),
        is_cut,
    })
}

/// A file of a skill in the library, as it is on the disk now.
#[tauri::command(async)]
pub fn read_skill(id: SkillId, path: String, panel: State<'_, Panel>) -> Result<TextView, Problem> {
    let library = panel.library();
    show(&library.read_as_it_is(&library.find(id)?)?, &path)
}

/// The same for changing it, so nothing is spelled out.
#[tauri::command(async)]
pub fn edit_skill(id: SkillId, path: String, panel: State<'_, Panel>) -> Result<String, Problem> {
    let library = panel.library();
    let package = library.read(&library.find(id)?)?;
    let file = package.get(&path).ok_or(Problem::Outdated)?;
    String::from_utf8(file.bytes.clone()).map_err(|_| Problem::Failed)
}

#[tauri::command(async)]
pub fn write_skill(
    id: SkillId,
    path: String,
    text: String,
    panel: State<'_, Panel>,
) -> Result<(), Problem> {
    let library = panel.library();
    let skill = library.find(id)?;
    let package = library.read(&skill)?;
    if package.get(&path).is_none() {
        return Err(Problem::Outdated);
    }
    let new = package.with(&path, &text)?;
    if new == package {
        return Ok(());
    }
    let is_edited = skill.source != Source::Own;
    let license = License {
        name: new.about()?.license,
        ..skill.license.clone()
    };
    library.put(Some(&skill), &new, skill.source.clone(), license, is_edited)?;
    Ok(())
}

#[tauri::command(async)]
pub fn create_skill(
    name: String,
    description: String,
    instructions: String,
    panel: State<'_, Panel>,
) -> Result<SkillId, Problem> {
    let package = Package::written(&name, &description, &instructions)?;
    panel
        .library()
        .put(None, &package, Source::Own, License::default(), false)
}

#[tauri::command(async)]
pub fn remove_skill(id: SkillId, panel: State<'_, Panel>) -> Result<(), Problem> {
    panel.library().remove(id)
}

/// The user agrees to files that were changed outside of the app. The checks for new skills
/// hold for them as well. `files` are those that the user has seen.
#[tauri::command(async)]
pub fn accept_skill(
    id: SkillId,
    files: Vec<FileNote>,
    panel: State<'_, Panel>,
) -> Result<(), Problem> {
    let library = panel.library();
    let skill = library.find(id)?;
    let package = library.read_as_it_is(&skill)?;
    if package.notes() != files {
        return Err(Problem::Outdated);
    }
    library.put(
        Some(&skill),
        &package,
        skill.source.clone(),
        skill.license.clone(),
        true,
    )?;
    Ok(())
}

/// Takes effect with the next message of the bot.
#[tauri::command(async)]
pub fn assign_skill(
    id: SkillId,
    bot: BotId,
    is_on: bool,
    panel: State<'_, Panel>,
) -> Result<(), Problem> {
    panel.library().assign(id, bot, is_on)
}

/// Where the user wants to look for skills.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Folder(String),
    Link(String),
}

/// Matches `FoundSkills` in src/panel/view.ts.
#[derive(Serialize)]
pub struct FoundView {
    draft: u32,
    source: SourceView,
    skills: Vec<Found>,
    /// The folders of those that are in the library.
    known: Vec<String>,
}

#[tauri::command(async)]
pub fn look_for_skills(
    place: Place,
    panel: State<'_, Panel>,
    drafts: State<'_, Drafts>,
) -> Result<FoundView, Problem> {
    let library = panel.library();
    let cancelled = drafts.begin();
    let (origin, mut skills) = match place {
        Place::Folder(path) => {
            let folder = folder_at(&path).map_err(|_| Problem::NoSkills)?;
            let folders = folder::find(&folder);
            let found = folders.iter().filter_map(|inner| {
                let path = inner.strip_prefix(&folder).ok()?.to_str()?;
                // As in a repository.
                Some(found_in(path.replace('\\', "/"), folder::read(inner)))
            });
            let found = found.collect();
            (Origin::Folder(folder), found)
        }
        Place::Link(link) => {
            let link = Link::read(&link).ok_or(Problem::BadLink)?;
            let github = GitHub::new();
            let (version, inside) = link.resolve(&github.refs(&link.repo)?)?;
            let dir = library.dir().ok_or(Problem::Failed)?;
            crate::files::create_dir(dir)?;
            let archive = github.download(&link.repo, &version.commit, dir, &cancelled)?;
            let contents = archive.look(&inside)?;
            let origin = Origin::GitHub {
                archive,
                repo: link.repo,
                version,
                license: contents.license,
            };
            (origin, contents.skills)
        }
    };
    if skills.is_empty() {
        return Err(Problem::NoSkills);
    }
    for skill in &mut skills {
        skill.name = reveal(&skill.name);
        skill.description = reveal(&skill.description);
    }
    let index = library.index().skills.clone();
    let is_known = |found: &&Found| {
        let source = origin.source(&found.path);
        index
            .iter()
            .any(|skill| is_same_place(&skill.source, &source))
    };
    let known = skills.iter().filter(is_known);
    let known = known.map(|found| found.path.clone()).collect();
    let source = SourceView::from(&origin.source(""));
    Ok(FoundView {
        draft: drafts.keep(origin, None, &cancelled)?,
        source,
        skills,
        known,
    })
}

fn found_in(path: String, package: std::io::Result<Result<Package, Flaw>>) -> Found {
    let package = package.unwrap_or_else(|_| Err(Flaw::Strange(MAIN.into())));
    let (about, flaw) = match package.and_then(|package| package.about()) {
        Ok(about) => (about, None),
        Err(flaw) => (Default::default(), Some(flaw)),
    };
    Found {
        path,
        name: about.name,
        description: about.description,
        flaw,
    }
}

/// Whether both are the same skill, in whichever version.
fn is_same_place(one: &Source, other: &Source) -> bool {
    match (one, other) {
        (Source::Folder { path: one }, Source::Folder { path: other }) => one == other,
        (
            Source::GitHub { repo, path, .. },
            Source::GitHub {
                repo: other,
                path: other_path,
                ..
            },
        ) => {
            // GitHub does not care about capital letters.
            repo.owner.eq_ignore_ascii_case(&other.owner)
                && repo.name.eq_ignore_ascii_case(&other.name)
                && path == other_path
        }
        _ => false,
    }
}

/// What the user has to see before they agree. Matches `SkillReview` in src/panel/view.ts.
#[derive(Serialize)]
pub struct ReviewView {
    text: TextView,
    files: Vec<FileNote>,
    license: License,
    /// What it would like to be allowed, and nobody gives it.
    ignored: Vec<String>,
}

#[tauri::command(async)]
pub fn review_skill(
    draft: u32,
    path: String,
    drafts: State<'_, Drafts>,
) -> Result<ReviewView, Problem> {
    drafts.with(draft, |draft| {
        let package = draft.see(&path)?.clone();
        Ok(ReviewView {
            text: show(&package, MAIN)?,
            files: package.notes(),
            license: draft.origin.license(&package),
            ignored: package.about()?.ignored,
        })
    })
}

/// A file of a skill that is not installed yet.
#[tauri::command(async)]
pub fn read_draft(
    draft: u32,
    path: String,
    file: String,
    drafts: State<'_, Drafts>,
) -> Result<TextView, Problem> {
    drafts.with(draft, |draft| show(draft.see(&path)?, &file))
}

/// Only copies files. Nothing in them is run.
#[tauri::command(async)]
pub fn install_skills(
    draft: u32,
    paths: Vec<String>,
    panel: State<'_, Panel>,
    drafts: State<'_, Drafts>,
) -> Result<Vec<SkillId>, Problem> {
    let library = panel.library();
    drafts.with(draft, |draft| {
        let seen = paths.iter().map(|path| {
            let package = draft.seen.get(path).ok_or(Problem::Outdated)?;
            Ok((path, package))
        });
        let seen: Vec<_> = seen.collect::<Result<_, Problem>>()?;
        let ids = seen.into_iter().map(|(path, package)| {
            let origin = &draft.origin;
            library.put(
                None,
                package,
                origin.source(path),
                origin.license(package),
                false,
            )
        });
        ids.collect()
    })
}

/// The user has closed the window.
#[tauri::command(async)]
pub fn cancel_skills(drafts: State<'_, Drafts>) {
    drafts.begin();
}

/// How a file differs from the one that is installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Change {
    Added,
    Removed,
    Changed,
}

/// Matches `SkillUpdate` in src/panel/view.ts.
#[derive(Serialize)]
pub struct UpdateView {
    /// `None` if there is nothing new.
    draft: Option<u32>,
    source: SourceView,
    files: Vec<ChangedView>,
    license: License,
    is_license_new: bool,
    ignored: Vec<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct ChangedView {
    path: String,
    change: Change,
    kind: Kind,
    added: usize,
    removed: usize,
}

fn compare(old: &Package, new: &Package) -> Vec<ChangedView> {
    let gone = old.files().filter(|(path, _)| new.get(path).is_none());
    let all = new.files().chain(gone);
    let changed = all.filter_map(|(path, file)| {
        let change = match (old.get(path), new.get(path)) {
            (None, _) => Change::Added,
            (_, None) => Change::Removed,
            (Some(old), Some(new)) if old.bytes != new.bytes => Change::Changed,
            _ => return None,
        };
        let diff = diff(old, new, path);
        let lines = || diff.iter().flat_map(|diff| diff.hunks.iter().flatten());
        let count = |kind| lines().filter(|line| line.kind == kind).count();
        Some(ChangedView {
            path: path.to_owned(),
            change,
            kind: file.kind,
            added: count(LineKind::Added),
            removed: count(LineKind::Removed),
        })
    });
    let mut changed: Vec<ChangedView> = changed.collect();
    changed.sort_by(|one, other| {
        (one.path != MAIN, &one.path).cmp(&(other.path != MAIN, &other.path))
    });
    changed
}

fn diff(old: &Package, new: &Package, path: &str) -> Option<Diff> {
    let bytes = |package: &Package| {
        let file = package.get(path).filter(|file| file.kind != Kind::Binary)?;
        Some(reveal(&String::from_utf8_lossy(&file.bytes)).into_bytes())
    };
    compare_versions(bytes(old), bytes(new))
}

/// Looks for a newer version, and changes nothing.
#[tauri::command(async)]
pub fn look_for_update(
    id: SkillId,
    panel: State<'_, Panel>,
    drafts: State<'_, Drafts>,
) -> Result<UpdateView, Problem> {
    let library = panel.library();
    let skill = library.find(id)?;
    let installed = library.read(&skill)?;
    let cancelled = drafts.begin();
    let (origin, path) = match &skill.source {
        Source::Own => return Err(Problem::NotFound),
        Source::Folder { path } => (Origin::Folder(path.clone()), String::new()),
        Source::GitHub {
            repo,
            version,
            path,
        } => {
            let github = GitHub::new();
            let new = github.refs(repo)?.version(version.reference.as_deref())?;
            if new.commit == version.commit {
                return Ok(UpdateView {
                    draft: None,
                    source: SourceView::from(&skill.source),
                    files: Vec::new(),
                    license: skill.license,
                    is_license_new: false,
                    ignored: Vec::new(),
                });
            }
            let dir = library.dir().ok_or(Problem::Failed)?;
            let archive = github.download(repo, &new.commit, dir, &cancelled)?;
            let license = archive.look(path)?.license;
            let origin = Origin::GitHub {
                archive,
                repo: repo.clone(),
                version: new,
                license,
            };
            (origin, path.clone())
        }
    };
    let new = origin.read(&path)?;
    let license = origin.license(&new);
    let mut view = UpdateView {
        draft: None,
        source: SourceView::from(&origin.source(&path)),
        files: compare(&installed, &new),
        is_license_new: license != skill.license,
        license,
        ignored: new.about()?.ignored,
    };
    if view.files.is_empty() && !view.is_license_new {
        return Ok(view);
    }
    let draft = drafts.keep(origin, Some(skill), &cancelled)?;
    drafts.with(draft, |draft| {
        draft.seen.insert(path, new);
        Ok(())
    })?;
    view.draft = Some(draft);
    Ok(view)
}

/// The lines of one file that an update would change.
#[tauri::command(async)]
pub fn update_diff(
    draft: u32,
    file: String,
    panel: State<'_, Panel>,
    drafts: State<'_, Drafts>,
) -> Result<Option<Diff>, Problem> {
    let library = panel.library();
    drafts.with(draft, |draft| {
        let (Some(old), Some(new)) = (&draft.old, draft.seen.values().next()) else {
            return Err(Problem::Outdated);
        };
        Ok(diff(&library.read(old)?, new, &file))
    })
}

/// Installs exactly what the user has seen the differences of.
#[tauri::command(async)]
pub fn update_skill(
    draft: u32,
    panel: State<'_, Panel>,
    drafts: State<'_, Drafts>,
) -> Result<(), Problem> {
    let library = panel.library();
    drafts.with(draft, |draft| {
        let (Some(old), Some((path, new))) = (&draft.old, draft.seen.first_key_value()) else {
            return Err(Problem::Outdated);
        };
        let (source, license) = (draft.origin.source(path), draft.origin.license(new));
        // The folder is the one of the skill itself.
        let source = match source {
            Source::Folder { .. } => old.source.clone(),
            source => source,
        };
        library.put(Some(old), new, source, license, false)?;
        Ok(())
    })?;
    drafts.begin();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        agent::engine::Engine,
        panel::folder::tests::TempDir,
        skills::format::tests::{package, skill},
    };

    #[test]
    fn shows_what_an_update_changes() {
        let old = package(
            "tea",
            &[("a.md", "1\n2\n"), ("gone.md", "x\n"), ("same.md", "x")],
        );
        let new = package(
            "tea",
            &[
                ("a.md", "1\n3\n4\n"),
                ("new.sh", "echo\n"),
                ("same.md", "x"),
            ],
        );
        let changes = compare(&old, &new);
        let changes = changes
            .iter()
            .map(|it| (&*it.path, it.change, it.kind, it.added, it.removed));
        assert_eq!(
            changes.collect::<Vec<_>>(),
            [
                ("a.md", Change::Changed, Kind::Text, 2, 1),
                ("gone.md", Change::Removed, Kind::Text, 0, 1),
                ("new.sh", Change::Added, Kind::Script, 1, 0),
            ]
        );
        assert_eq!(compare(&old, &old), []);
    }

    #[test]
    fn spells_out_what_hides_in_a_text() {
        let package = package("tea", &[("a.md", "Hi\u{e0041}\u{202e}")]);
        let shown = show(&package, "a.md").unwrap();
        assert_eq!(shown.text.as_deref(), Some("Hi<U+E0041><U+202E>"));
        assert!(matches!(show(&package, "b.md"), Err(Problem::Outdated)));
    }

    #[test]
    fn installs_only_what_the_user_has_seen() {
        let temp = TempDir::new();
        std::fs::write(temp.0.join(MAIN), skill("tea", "Old")).unwrap();
        let drafts = Drafts::default();
        let cancelled = drafts.begin();
        let id = drafts
            .keep(Origin::Folder(temp.0.clone()), None, &cancelled)
            .unwrap();
        let seen = drafts.with(id, |draft| Ok(draft.see("")?.clone())).unwrap();
        std::fs::write(temp.0.join(MAIN), skill("tea", "New")).unwrap();
        let again = drafts.with(id, |draft| Ok(draft.see("")?.clone())).unwrap();
        assert_eq!(seen, again);
        // Another window has taken its place.
        drafts.begin();
        assert!(cancelled.load(Ordering::Relaxed));
        assert_eq!(drafts.with(id, |_| Ok(())), Err(Problem::Outdated));
        let late = drafts.keep(Origin::Folder(temp.0.clone()), None, &cancelled);
        assert_eq!(late, Err(Problem::Cancelled));
    }

    #[test]
    fn says_who_gets_how_much() {
        let temp = TempDir::new();
        let library = Library::open(Some(temp.0.clone()));
        let tea = super::super::tests::add(&library, "tea", &[]);
        let role = crate::team::Role::Builder;
        let mut bots = [1, 2].map(|id| Bot::new(BotId(id), role));
        bots[1].engine = Engine::Antigravity;
        for id in [1, 2, 3] {
            library.assign(tea, BotId(id), true).unwrap();
        }
        let views = view(&library, &bots);
        let users = views[0].bots.iter().map(|user| (user.bot.0, user.reach));
        assert_eq!(
            users.collect::<Vec<_>>(),
            [(1, Reach::Files), (2, Reach::Text)]
        );
    }
}
