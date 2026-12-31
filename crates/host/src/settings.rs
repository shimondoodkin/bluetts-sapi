//! The helper's settings, `settings.json` in the data folder.

use std::{fs, io, path::Path, time::Duration};

use bluetts_voices::{keep_aside, write_whole};
use serde::{Deserialize, Serialize};
use windows_registry::Key;

use crate::lifetime::Waits;

/// Where Windows looks for programs to start at sign-in, below `HKCU`.
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// How long to stay with no program connected; `None` is for ever.
    pub unused_secs: Option<u64>,
    /// How long to stay with programs connected but silent.
    pub silent_secs: Option<u64>,
    /// Never leave, and start at sign-in.
    pub keep_running: bool,
    /// How the voices run: a [`crate::modes::Mode`] id.
    pub run: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self { unused_secs: Some(120), silent_secs: Some(600), keep_running: false, run: "cpu-int8".into() }
    }
}

impl Settings {
    pub fn waits(&self) -> Waits {
        let wait = |secs: Option<u64>| secs.filter(|_| !self.keep_running).map(Duration::from_secs);
        Waits { unused: wait(self.unused_secs), silent: wait(self.silent_secs) }
    }
}

/// The settings in force, or `None` when the file is there but cannot be used.
/// A damaged one is kept beside it (`settings.json.bad`).
pub fn read(home: &Path) -> Option<Settings> {
    let file = home.join("settings.json");
    let bytes = match fs::read(&file) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Some(Settings::default()),
        Err(e) => {
            eprintln!("cannot read the settings: {e}");
            return None;
        }
    };
    serde_json::from_slice(&bytes)
        .map_err(|e| {
            eprintln!("cannot read the settings: {e}");
            let _ = keep_aside(&file);
        })
        .ok()
}

/// [`read`], with the defaults when there is nothing to use. Never fails.
pub fn load(home: &Path) -> Settings {
    read(home).unwrap_or_default()
}

pub fn save(home: &Path, settings: &Settings) -> io::Result<()> {
    write_whole(&home.join("settings.json"), &serde_json::to_vec_pretty(settings)?)
}

/// Adds or removes the sign-in entry under `root` (`HKCU`).
pub fn set_start_at_sign_in(root: &Key, exe: &Path, on: bool) -> windows_registry::Result<()> {
    let run = root.create(RUN)?;
    if on {
        run.set_string("BlueTTS", &format!("\"{}\" --background", exe.display()))
    } else if run.get_string("BlueTTS").is_ok() {
        run.remove_value("BlueTTS")
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::PathBuf, time::Duration};

    use windows_registry::CURRENT_USER;

    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("bluetts-settings-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn defaults_are_two_and_ten_minutes() {
        let s = load(&dir("defaults"));
        assert_eq!(s, Settings { unused_secs: Some(120), silent_secs: Some(600), keep_running: false, run: "cpu-int8".into() });
    }

    #[test]
    fn keep_running_means_never() {
        let waits = Settings { keep_running: true, ..Settings::default() }.waits();
        assert_eq!((waits.unused, waits.silent), (None, None));
        let waits = Settings::default().waits();
        assert_eq!(waits.unused, Some(Duration::from_secs(120)));
        assert_eq!(waits.silent, Some(Duration::from_secs(600)));
    }

    #[test]
    fn never_is_saved_as_never() {
        let d = dir("never");
        let s = Settings { unused_secs: None, silent_secs: Some(3600), keep_running: false, run: "cuda".into() };
        save(&d, &s).unwrap();
        save(&d, &s).unwrap();
        assert_eq!(load(&d), s);
    }

    #[test]
    fn a_damaged_file_is_kept_aside() {
        let d = dir("damaged");
        fs::write(d.join("settings.json"), "{").unwrap();
        assert_eq!(load(&d), Settings::default());
        assert_eq!(fs::read_to_string(d.join("settings.json.bad")).unwrap(), "{");
    }

    #[test]
    fn only_settings_that_were_read_are_acted_on() {
        let d = dir("known");
        assert_eq!(read(&d), Some(Settings::default()));
        fs::write(d.join("settings.json"), "{").unwrap();
        assert_eq!(read(&d), None);
    }

    #[test]
    fn sign_in_entry_is_written_and_removed() {
        let root = format!(r"Software\BlueTTS\TestRun{}", std::process::id());
        let key = CURRENT_USER.create(&root).unwrap();
        let exe = PathBuf::from(r"C:\x\bluetts-sapi-host.exe");
        set_start_at_sign_in(&key, &exe, true).unwrap();
        let run = CURRENT_USER.open(format!(r"{root}\{RUN}")).unwrap();
        assert_eq!(run.get_string("BlueTTS").unwrap(), r#""C:\x\bluetts-sapi-host.exe" --background"#);
        set_start_at_sign_in(&key, &exe, false).unwrap();
        set_start_at_sign_in(&key, &exe, false).unwrap();
        assert!(run.get_string("BlueTTS").is_err());
        CURRENT_USER.remove_tree(&root).unwrap();
    }
}
