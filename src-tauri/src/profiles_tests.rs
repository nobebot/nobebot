use super::*;
use crate::{
    panel::folder::tests::TempDir,
    settings::Language,
    team::{BotId, Team, TeamId},
};

fn dirs(temp: &TempDir) -> Dirs {
    Dirs {
        config: temp.0.join("config"),
        data: temp.0.join("data"),
    }
}

fn load(temp: &TempDir) -> Profiles {
    Profiles::load(Some(dirs(temp))).unwrap()
}

fn put(file: PathBuf, content: &str) -> PathBuf {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, content).unwrap();
    file
}

const LOOK: Look = Look {
    shape: Shape::Circle,
    color: Color::Violet,
};

fn create(profiles: &Profiles, name: &str) -> ProfileId {
    let mut values = Values::default();
    values.language = Some(Language::Polish);
    profiles.create(name, LOOK, &values).unwrap().id
}

fn ids(profiles: &Profiles) -> Vec<ProfileId> {
    let shared = profiles.get();
    shared.profiles.iter().map(|it| it.id.clone()).collect()
}

/// What a version without profiles has left.
fn old_version(temp: &TempDir) -> [PathBuf; 3] {
    let Dirs { config, data } = dirs(temp);
    let mut team = Team::standard(TeamId(7), BotId(20));
    team.name = "Shop".into();
    let team = serde_json::to_string(&team).unwrap();
    let settings = format!(
        r#"{{ "teams": [{team}], "current": 7, "last_id": 28, "language": "english",
              "off": ["antigravity"], "on": ["claude"],
              "folders": [{{ "path": "/shop", "trusted": "/shop" }}], "was_welcomed": true }}"#
    );
    [
        put(config.join("panel.json"), &settings),
        put(data.join("tabs/28.json"), r#"{ "id": 28, "team": 7 }"#),
        put(data.join("endpoint.json"), "of the receiver"),
    ]
}

#[test]
fn the_first_profile_gets_everything_from_older_versions() {
    let temp = TempDir::new();
    let files = old_version(&temp);
    let before = files.clone().map(|file| fs::read(file).unwrap());
    let profiles = load(&temp);

    let place = profiles.current_place();
    assert_eq!(place.settings(), Some(temp.0.join("config")));
    assert_eq!(place.tabs(), Some(temp.0.join("data/tabs")));
    let settings = Settings::load(place.settings());
    let first = settings.get().teams[0].clone();
    assert_eq!((first.id, first.name.as_str()), (TeamId(7), "Shop"));
    assert!(settings.get().known_folders()[0].trusted.is_some());
    // Nothing was moved or written anew.
    assert_eq!(files.map(|file| fs::read(file).unwrap()), before);

    // What belongs to the computer is for all profiles.
    let shared = profiles.get().clone();
    assert!(shared.is_on(Engine::Claude) && !shared.is_on(Engine::Antigravity));
    assert!(shared.was_welcomed);
}

#[test]
fn looks_for_updates_until_the_user_turns_it_off() {
    let temp = TempDir::new();
    let profiles = load(&temp);
    assert!(profiles.get().looks_for_updates);
    profiles.change(|shared| shared.looks_for_updates = false);
    let second = create(&profiles, "Work");
    profiles.select(&second);
    assert!(!load(&temp).get().looks_for_updates, "for all profiles");
}

#[test]
fn an_id_stays() {
    let temp = TempDir::new();
    let profiles = load(&temp);
    let first = profiles.get().current().id.clone();
    assert!(!profiles.get().was_welcomed, "somebody new");
    let second = create(&profiles, "Work");
    profiles.select(&second);
    assert_ne!(first, second);
    for id in [&first, &second] {
        assert_eq!(ProfileId::read(&id.0).as_ref(), Some(id));
    }
    let again = load(&temp);
    assert_eq!(ids(&again), [first, second.clone()]);
    assert_eq!(again.get().current().id, second);
}

#[test]
fn only_an_id_can_name_a_folder() {
    let right = "0b5c1f9e-0f5b-4a53-9d0a-0123456789ab";
    assert!(ProfileId::read(right).is_some());
    for wrong in [
        "",
        "..",
        "../../../../../etc/passwd/0123456789a",
        "/b5c1f9e-0f5b-4a53-9d0a-0123456789ab",
        &right.to_uppercase(),
        &right[1..],
        &format!("{right}0"),
        &right.replace('0', "ż"),
    ] {
        assert_eq!(ProfileId::read(wrong), None, "{wrong}");
        assert!(serde_json::from_value::<ProfileId>(wrong.into()).is_err());
    }
}

#[test]
fn every_profile_has_files_of_its_own() {
    let temp = TempDir::new();
    let profiles = load(&temp);
    let second = create(&profiles, "  Work <b>");
    let shared = profiles.get().clone();
    assert_eq!(shared.find(&second).unwrap().name, "Work b");

    let first = profiles.current_place();
    let place = profiles.place(&second).unwrap();
    assert_ne!(place.settings(), first.settings());
    assert_ne!(place.tabs(), first.tabs());
    assert_ne!(place.stats(), first.stats());
    // It speaks the same language from the beginning.
    let settings = Settings::load(place.settings());
    assert_eq!(settings.get().language, Some(Language::Polish));
}

#[test]
fn finds_the_profiles_again_without_the_list() {
    let temp = TempDir::new();
    old_version(&temp);
    let second = create(&load(&temp), "Work");
    put(temp.0.join("config/profiles/notes/panel.json"), "{}");
    let list = temp.0.join("config/app.json");
    for broken in [
        "{",
        r#"{ "profiles": [], "current": "0b5c1f9e-0f5b-4a53-9d0a-0123456789ab" }"#,
    ] {
        fs::write(&list, broken).unwrap();
        let profiles = load(&temp);
        assert_eq!(profiles.get().profiles.len(), 2);
        assert!(profiles.get().current().is_first, "with the old data");
        assert_eq!(ids(&profiles)[1], second);
        let aside = fs::read_to_string(temp.0.join("config/app.broken.json"));
        assert_eq!(aside.unwrap(), broken);
    }
}

#[test]
fn removing_a_profile_leaves_the_others_alone() {
    let temp = TempDir::new();
    let [.., tab, endpoint] = old_version(&temp);
    let profiles = load(&temp);
    let first = profiles.get().current().id.clone();
    let [second, third] = ["Work", "Home"].map(|name| create(&profiles, name));
    let own = |id: &ProfileId| profiles.place(id).unwrap().tabs().unwrap().join("1.json");
    let [second_tab, third_tab] = [&second, &third].map(|id| put(own(id), "{}"));

    assert_eq!(profiles.remove(&first), Err(Problem::InUse));
    profiles.remove(&second).unwrap();
    assert!(!second_tab.exists() && third_tab.exists() && tab.exists());
    assert_eq!(profiles.remove(&second), Err(Problem::Failed), "gone");

    // The first one shares its folder with everything else.
    profiles.select(&third);
    profiles.remove(&first).unwrap();
    assert!(!tab.exists() && !temp.0.join("config/panel.json").exists());
    assert!(third_tab.exists() && endpoint.exists());
    assert_eq!(ids(&load(&temp)), [third]);
}

#[test]
fn a_picture_belongs_to_one_profile() {
    let temp = TempDir::new();
    let profiles = load(&temp);
    let second = create(&profiles, "Work");
    profiles.set_picture(Some(b"small")).unwrap();
    let has_picture = |profiles: &Profiles, id: &ProfileId| {
        let shared = profiles.get();
        shared.find(id).unwrap().has_picture
    };
    let first = profiles.get().current().id.clone();
    assert!(has_picture(&profiles, &first) && !has_picture(&profiles, &second));
    assert_eq!(fs::read(temp.0.join("data/picture.png")).unwrap(), b"small");
    for _ in 0..2 {
        profiles.set_picture(None).unwrap();
    }
    assert!(!has_picture(&profiles, &first));
    assert!(!temp.0.join("data/picture.png").exists());
}

#[test]
fn saves_nothing_without_folders() {
    let profiles = Profiles::load(None).unwrap();
    create(&profiles, "Work");
    assert_eq!(profiles.current_place().settings(), None);
    assert!(!profiles.get().was_welcomed);
}

#[test]
fn a_profile_is_new_only_once() {
    let profiles = Profiles::load(None).unwrap();
    let second = create(&profiles, "Work");
    assert!(profiles.is_first_visit());
    assert!(!profiles.is_first_visit());
    profiles.select(&second);
    assert!(profiles.is_first_visit());
}

#[test]
fn experiments_are_off_until_the_user_wants_them() {
    let mut shared = Profiles::load(None).unwrap().get().clone();
    assert!(shared.is_on(Engine::OpenCode) && !shared.is_on(Engine::Claude));
    for enabled in [true, false, true] {
        for engine in Engine::ALL {
            shared.switch(engine, enabled);
            assert_eq!(shared.is_on(engine), enabled);
        }
    }
    let json = serde_json::to_string(&shared).unwrap();
    let json = json.replace("[\"", "[\"of the future\",\"");
    let read: Shared = serde_json::from_str(&json).unwrap();
    assert_eq!(read, shared, "it only skips what it does not know");
}
