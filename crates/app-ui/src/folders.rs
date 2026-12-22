//! Which folders a vault uses: daily notes, templates and added files. They are kept in the vault's own
//! `.regolith/settings.toml` under `folders`, so they travel with the vault. That file can come from someone
//! else, so what it says is checked when it is read as well as when it is typed.

use std::path::{Path, PathBuf};

use regolith_markdown_app_model::{Value, parse_settings};
use regolith_markdown_vault_core::{CivilDate, DailySettings, VaultPath, daily_note_path};

/// One of the settings, in the order they are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FolderKey {
    Daily,
    DailyFormat,
    DailyTemplate,
    Templates,
    Attachments,
}

impl FolderKey {
    pub(crate) const ALL: [FolderKey; 5] = [
        FolderKey::Daily,
        FolderKey::DailyFormat,
        FolderKey::DailyTemplate,
        FolderKey::Templates,
        FolderKey::Attachments,
    ];

    fn setting(self) -> &'static str {
        match self {
            FolderKey::Daily => "folders.daily",
            FolderKey::DailyFormat => "folders.daily_format",
            FolderKey::DailyTemplate => "folders.daily_template",
            FolderKey::Templates => "folders.templates",
            FolderKey::Attachments => "folders.attachments",
        }
    }

    /// The message shown before the box.
    pub(crate) fn label_key(self) -> &'static str {
        match self {
            FolderKey::Daily => "settings.folder_daily",
            FolderKey::DailyFormat => "settings.folder_daily_format",
            FolderKey::DailyTemplate => "settings.folder_daily_template",
            FolderKey::Templates => "settings.folder_templates",
            FolderKey::Attachments => "settings.folder_attachments",
        }
    }

    /// What an empty box means, shown in it.
    pub(crate) fn placeholder_key(self) -> &'static str {
        match self {
            FolderKey::Daily => "settings.folder_daily_default",
            FolderKey::DailyFormat => "settings.folder_daily_format_default",
            FolderKey::DailyTemplate => "settings.folder_daily_template_default",
            FolderKey::Templates => "settings.folder_templates_default",
            FolderKey::Attachments => "settings.folder_attachments_default",
        }
    }
}

/// The folders of a vault. An empty text is the default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Folders {
    values: [String; 5],
}

/// Where files added to a note go when the vault does not say.
pub(crate) const ATTACHMENTS: &str = "attachments";

impl Folders {
    pub(crate) fn get(&self, key: FolderKey) -> &str {
        &self.values[key as usize]
    }

    fn set(&mut self, key: FolderKey, value: String) {
        self.values[key as usize] = value;
    }

    /// The settings a daily note is made with.
    pub(crate) fn daily(&self) -> DailySettings {
        let format = self.get(FolderKey::DailyFormat);
        DailySettings {
            folder: self.get(FolderKey::Daily).to_string(),
            format: if format.is_empty() {
                DailySettings::default().format
            } else {
                format.to_string()
            },
        }
    }

    pub(crate) fn daily_template(&self) -> Option<VaultPath> {
        VaultPath::new(self.get(FolderKey::DailyTemplate)).ok()
    }

    pub(crate) fn attachments(&self) -> &str {
        match self.get(FolderKey::Attachments) {
            "" => ATTACHMENTS,
            folder => folder,
        }
    }

    /// The folders with the texts a person typed. The error is the message to show.
    pub(crate) fn typed(texts: &[(FolderKey, String)]) -> Result<Folders, &'static str> {
        let mut folders = Folders::default();
        for (key, text) in texts {
            let text = text.trim().trim_matches('/');
            if text.is_empty() {
                continue;
            }
            let mut value = text.to_string();
            if *key == FolderKey::DailyTemplate && !value.to_lowercase().ends_with(".md") {
                value.push_str(".md");
            }
            let hidden = value.split('/').any(|part| part.starts_with('.'));
            let allowed_hidden = *key == FolderKey::Templates && value == ".regolith/templates";
            if VaultPath::new(&value).is_err() || (hidden && !allowed_hidden) {
                return Err("settings.folder_bad");
            }
            folders.set(*key, value);
        }
        let day = |year, month, day| CivilDate { year, month, day };
        let paths: Vec<_> = [
            day(2026, 1, 2),
            day(2026, 1, 3),
            day(2026, 2, 2),
            day(2027, 1, 2),
        ]
        .into_iter()
        .map(|date| daily_note_path(&folders.daily(), date).ok())
        .collect();
        // Two days that share a file would write into each other.
        if paths.contains(&None) || paths[1..].contains(&paths[0]) {
            return Err("settings.folder_bad_format");
        }
        Ok(folders)
    }
}

/// Today by the application's clock.
pub(crate) fn today() -> CivilDate {
    use regolith_markdown_workspace::Clock as _;
    crate::clock::SystemClock.now().date
}

pub(crate) fn settings_path(root: &Path) -> PathBuf {
    root.join(".regolith").join("settings.toml")
}

/// The folders the vault at `root` asks for. With an entry that cannot be used all are the defaults, and the
/// second part says why.
pub(crate) fn load(root: &Path) -> (Folders, Option<String>) {
    let text = match std::fs::read_to_string(settings_path(root)) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Folders::default(), None),
        Err(e) => return (Folders::default(), Some(e.to_string())),
    };
    let doc = match parse_settings(&text) {
        Ok(doc) => doc,
        Err(e) => return (Folders::default(), Some(e.to_string())),
    };
    let texts: Vec<(FolderKey, String)> = FolderKey::ALL
        .into_iter()
        .filter_map(|key| match doc.get(key.setting()) {
            Some(Value::Str(text)) => Some((key, text)),
            _ => None,
        })
        .collect();
    match Folders::typed(&texts) {
        Ok(folders) => (folders, None),
        Err(reason) => (Folders::default(), Some(reason.to_string())),
    }
}

/// Write the folders into the vault's settings file. Everything else in it stays as it is.
pub(crate) fn save(root: &Path, folders: &Folders) -> Result<(), String> {
    let path = settings_path(root);
    let existing = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    let mut doc = parse_settings(&existing).map_err(|e| e.to_string())?;
    for key in FolderKey::ALL {
        match folders.get(key) {
            "" => {
                doc.remove(key.setting());
            }
            text => doc.set(key.setting(), Value::Str(text.to_string())),
        }
    }
    let text = doc.to_toml();
    if text == existing {
        return Ok(());
    }
    crate::themepref::write_atomic(&path, &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(key: FolderKey, text: &str) -> Result<Folders, &'static str> {
        Folders::typed(&[(key, text.to_string())])
    }

    #[test]
    fn typed_folders_are_checked() {
        let ok = |key, text| one(key, text).expect("allowed").get(key).to_string();
        assert_eq!(ok(FolderKey::Daily, " /Journal/Days/ "), "Journal/Days");
        assert_eq!(
            ok(FolderKey::DailyTemplate, "Templates/Day"),
            "Templates/Day.md"
        );
        assert_eq!(
            ok(FolderKey::DailyFormat, "YYYY/MM/YYYY-MM-DD"),
            "YYYY/MM/YYYY-MM-DD"
        );
        assert_eq!(
            ok(FolderKey::Templates, ".regolith/templates"),
            ".regolith/templates"
        );
        assert_eq!(ok(FolderKey::Attachments, "  "), "");
        for bad in [
            "../outside",
            "a/../../b",
            "a//b",
            ".git",
            ".obsidian/x",
            "a\\b",
        ] {
            assert!(one(FolderKey::Attachments, bad).is_err(), "{bad}");
        }
        // Every day of a month, or the same day of each year, in one file.
        for bad in ["YYYY-MM", "[Diary]", "MM-DD"] {
            assert_eq!(
                one(FolderKey::DailyFormat, bad),
                Err("settings.folder_bad_format"),
                "{bad}"
            );
        }
    }

    #[test]
    fn the_vaults_file_keeps_everything_else() {
        let dir = regolith_markdown_testkit::tempdir::TempDir::new("folders").expect("a folder");
        assert_eq!(load(dir.path()), (Folders::default(), None));
        let path = settings_path(dir.path());
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("made");
        std::fs::write(&path, "# mine\n[blocks]\ntimeout_ms = 900 # slow\n").expect("written");
        let folders = Folders::typed(&[
            (FolderKey::Daily, "Journal".to_string()),
            (FolderKey::Attachments, "files".to_string()),
        ])
        .expect("allowed");
        save(dir.path(), &folders).expect("saved");
        assert_eq!(load(dir.path()), (folders, None));
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(
            text.starts_with("# mine\n[blocks]\ntimeout_ms = 900 # slow\n"),
            "{text}"
        );
        save(dir.path(), &Folders::default()).expect("saved");
        assert_eq!(load(dir.path()), (Folders::default(), None));
        // A vault from someone else cannot point outside itself.
        std::fs::write(&path, "[folders]\nattachments = \"../../x\"\n").expect("written");
        let (folders, problem) = load(dir.path());
        assert_eq!(folders.attachments(), "attachments");
        assert!(problem.is_some());
        // A file that does not parse is left alone.
        std::fs::write(&path, "[folders\n").expect("written");
        assert!(save(dir.path(), &Folders::default()).is_err());
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "[folders\n");
    }
}
