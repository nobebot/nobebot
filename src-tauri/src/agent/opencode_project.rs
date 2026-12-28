//! What OpenCode runs in a project without asking. Tested with OpenCode 2.6.7.

use std::{
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
};

use serde_json::{Map, Value};

/// Settings in a project that cannot start a program. All others may, or may in
/// a later version: plugins, MCP servers, formatters, shells, packages.
const HARMLESS: [&str; 5] = [
    "$schema",
    "instructions",
    "model",
    "permission",
    "permissions",
];

macro_rules! plugin_files {
    ($($name:literal),* $(,)?) => {
        [$(($name, include_str!(concat!("../../../plugins/opencode/", $name)))),*]
    };
}

/// Our own plugin, as far as it matters for what runs.
const OUR_PLUGIN: [(&str, &str); 9] = plugin_files![
    "package.json",
    "tsconfig.json",
    "src/activity.ts",
    "src/client.ts",
    "src/index.ts",
    "src/opencode.ts",
    "src/protocol.ts",
    "src/test-command.ts",
    "src/tracker.ts",
];
/// Parts of our plugin that nothing in `src` uses.
const NOT_LOADED: [&str; 2] = ["README.md", "test"];

/// Files and folders with which a project can make OpenCode run programs.
/// OpenCode looks in all parent folders, even outside of the repository.
pub fn programs_in(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for place in folder.ancestors() {
        let own = place.join(".opencode");
        for folder in [own.join("plugins"), own.join("plugin")] {
            found.extend(plugins_in(&folder));
        }
        let settings = [place, &own]
            .into_iter()
            .flat_map(|place| ["opencode.json", "opencode.jsonc"].map(|name| place.join(name)));
        found.extend(settings.filter(|file| may_run_programs(file)));
    }
    found
}

fn plugins_in(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let is_plugin = |path: &PathBuf| {
        let is_text = path.extension() == Some(OsStr::new("md"));
        let is_hidden = path.file_name().is_some_and(|name| {
            [".gitignore", ".gitkeep", ".DS_Store"]
                .iter()
                .any(|known| name == *known)
        });
        !is_text && !is_hidden && !is_our_plugin(path)
    };
    let mut plugins: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(is_plugin)
        .collect();
    plugins.sort();
    plugins
}

/// Whether these settings could start something. In doubt they could: names can
/// be written with escapes, and parts can come from other files.
fn may_run_programs(settings: &Path) -> bool {
    let text = match fs::read_to_string(settings) {
        Ok(text) => text,
        Err(error) => return !matches!(error.kind(), io::ErrorKind::NotFound),
    };
    // Fails for comments as well, although OpenCode allows them.
    let Ok(values) = serde_json::from_str::<Map<String, Value>>(&text) else {
        return true;
    };
    text.contains("{file:")
        || text.contains("{env:")
        || !values.keys().all(|key| HARMLESS.contains(&key.as_str()))
}

/// Whether this is a copy of the plugin of this very version of the app.
fn is_our_plugin(folder: &Path) -> bool {
    let has_only = |folder: &Path, known: &dyn Fn(&str) -> bool| {
        fs::read_dir(folder).is_ok_and(|mut entries| {
            entries
                .all(|entry| entry.is_ok_and(|entry| entry.file_name().to_str().is_some_and(known)))
        })
    };
    let is_ours = |name: &str| OUR_PLUGIN.iter().any(|(ours, _)| *ours == name);
    // Git may have changed the line endings.
    let normalize = |text: &str| text.replace("\r\n", "\n");
    let is_same = |(name, content): &(&str, &str)| {
        fs::read_to_string(folder.join(name))
            .is_ok_and(|text| normalize(&text) == normalize(content))
    };
    has_only(folder, &|name| {
        name == "src" || NOT_LOADED.contains(&name) || is_ours(name)
    }) && has_only(&folder.join("src"), &|name| is_ours(&format!("src/{name}")))
        && OUR_PLUGIN.iter().all(is_same)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::folder::tests::TempDir;

    fn write(folder: &Path, name: &str, content: &str) -> PathBuf {
        let file = folder.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, content).unwrap();
        file
    }

    /// What is found in the folder, without what is above it.
    fn found(folder: &Path) -> Vec<PathBuf> {
        let mut found = programs_in(folder);
        found.retain(|file| file.starts_with(folder));
        found
    }

    #[test]
    fn finds_plugins_also_outside_of_the_repository() {
        let temp = TempDir::new();
        let inner = temp.0.join("repo").join("src");
        fs::create_dir_all(&inner).unwrap();
        write(&temp.0, ".opencode/plugins/README.md", "text");
        assert!(found(&temp.0).is_empty());

        let file = write(&temp.0, ".opencode/plugins/a.ts", "");
        let package = write(&temp.0, ".opencode/plugin/b/index.js", "");
        let package = package.parent().unwrap().to_owned();
        assert_eq!(found(&temp.0), [file.clone(), package.clone()]);
        fs::create_dir(temp.0.join("repo").join(".git")).unwrap();
        let found = programs_in(&inner);
        assert!(found.contains(&file) && found.contains(&package));
    }

    #[test]
    fn knows_which_settings_may_run_programs() {
        for (settings, expected) in [
            ("{}", false),
            (r#"{ "model": "a/b", "permissions": [] }"#, false),
            (r#"{ "plugins": ["./x"] }"#, true),
            (r#"{ "\u0070lugins": ["./x"] }"#, true),
            (r#"{ "model": "{file:./x}" }"#, true),
            (r#"{ "mcp": { "servers": {} } }"#, true),
            (r#"{ "formatter": {} }"#, true),
            (r#"{ "providers": {} }"#, true),
            ("// text\n{}", true),
        ] {
            for name in ["opencode.json", ".opencode/opencode.jsonc"] {
                let temp = TempDir::new();
                let file = write(&temp.0, name, settings);
                let expected = if expected { vec![file] } else { Vec::new() };
                assert_eq!(found(&temp.0), expected, "{settings}");
            }
        }
    }

    #[test]
    fn trusts_our_own_plugin_only_as_it_is() {
        let copy = || {
            let temp = TempDir::new();
            let plugin = temp.0.join(".opencode").join("plugins").join("nobebot");
            for (name, content) in OUR_PLUGIN {
                write(&plugin, name, content);
            }
            (temp, plugin)
        };
        let (temp, plugin) = copy();
        assert!(found(&temp.0).is_empty());
        // These are not part of what runs.
        write(&plugin, "README.md", "older");
        write(&plugin, "test/client.test.ts", "older");
        assert!(found(&temp.0).is_empty());
        // On Windows, the files of this repository may have such line endings.
        for ending in ["\n", "\r\n"] {
            for (name, content) in OUR_PLUGIN {
                let content = content.replace("\r\n", "\n").replace('\n', ending);
                write(&plugin, name, &content);
            }
            assert!(found(&temp.0).is_empty(), "{ending:?}");
        }

        for name in [
            "src/index.ts",
            "src/other.ts",
            "index.ts",
            "package.json",
            "node_modules/a/index.js",
        ] {
            let (temp, plugin) = copy();
            write(&plugin, name, "changed");
            assert_eq!(found(&temp.0), [plugin], "{name}");
        }
        let (temp, plugin) = copy();
        fs::remove_file(plugin.join("src/tracker.ts")).unwrap();
        assert_eq!(found(&temp.0), [plugin]);
    }

    #[test]
    fn knows_all_files_of_our_plugin() {
        let plugin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins/opencode");
        assert!(is_our_plugin(&plugin), "OUR_PLUGIN is not up to date");
        let uses_tests = |(_, content): &(&str, &str)| content.contains("../");
        assert!(!OUR_PLUGIN.iter().any(uses_tests));
    }
}
