//! The voice catalog, `voices.json` in the data folder.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

#[cfg(windows)]
pub mod tokens;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Gender {
    Female,
    Male,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Voice {
    /// Fixed when the voice is created: programs remember it.
    pub id: String,
    pub name: String,
    pub gender: Gender,
    /// File name of the voice style, without folders.
    pub file: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "one")]
    pub speed: f32,
    /// The language Latin-script text is read in.
    #[serde(default = "english")]
    pub latin_lang: String,
}

fn yes() -> bool {
    true
}
fn one() -> f32 {
    1.0
}
fn english() -> String {
    "en".into()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Catalog {
    pub voices: Vec<Voice>,
}

/// `BLUETTS_HOME`, else `%LOCALAPPDATA%\BlueTTS`.
pub fn home() -> PathBuf {
    match std::env::var_os("BLUETTS_HOME") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("BlueTTS"),
    }
}

fn defaults() -> Catalog {
    let voice = |id: &str, name: &str, gender| Voice {
        id: id.into(),
        name: name.into(),
        gender,
        file: format!("{id}.json"),
        enabled: true,
        speed: 1.0,
        latin_lang: english(),
    };
    Catalog { voices: vec![voice("noa", "Noa", Gender::Female), voice("adam", "Adam", Gender::Male)] }
}

/// The id names a registry key and the file a file in the voices folder.
fn usable(v: &Voice) -> bool {
    let plain = |s: &str| !s.is_empty() && !s.contains(['\\', '/', ':', '\0']) && s != "." && s != "..";
    plain(&v.id) && plain(&v.file)
}

/// Never fails: a missing or unreadable catalog is the two default voices, and
/// an entry that cannot be used is left out.
pub fn load(home: &Path) -> Catalog {
    #[derive(Deserialize)]
    struct Raw {
        voices: Vec<serde_json::Value>,
    }
    let raw = fs::read(home.join("voices.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Raw>(&bytes).ok());
    let Some(raw) = raw else { return defaults() };
    Catalog {
        voices: raw
            .voices
            .into_iter()
            .filter_map(|v| serde_json::from_value::<Voice>(v).ok())
            .filter(usable)
            .collect(),
    }
}

/// Writes beside the catalog and renames over it, so readers see a whole file.
pub fn save(home: &Path, c: &Catalog) -> io::Result<()> {
    fs::create_dir_all(home)?;
    let temp = home.join(format!("voices.json.{}", std::process::id()));
    fs::write(&temp, serde_json::to_vec_pretty(c)?)?;
    fs::rename(&temp, home.join("voices.json"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("bluetts-voices-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn missing_catalog_gives_noa_and_adam() {
        let c = load(&dir("missing"));
        let ids: Vec<_> = c.voices.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids, ["noa", "adam"]);
        assert_eq!(c.voices[0].gender, Gender::Female);
        assert_eq!(c.voices[1].gender, Gender::Male);
        for v in &c.voices {
            assert!(v.enabled);
            assert_eq!(v.speed, 1.0);
            assert_eq!(v.latin_lang, "en");
            assert_eq!(v.file, format!("{}.json", v.id));
        }
    }

    #[test]
    fn bad_entry_is_skipped() {
        let d = dir("bad");
        fs::write(
            d.join("voices.json"),
            r#"{"voices":[
                {"id":"dana","name":"Dana","gender":"female","file":"dana.json"},
                {"name":"No Id","gender":"male","file":"x.json"},
                {"id":"a\\b","name":"Slash id","gender":"male","file":"x.json"},
                {"id":"up","name":"Path file","gender":"male","file":"..\\x.json"}
            ]}"#,
        )
        .unwrap();
        let c = load(&d);
        assert_eq!(c.voices.len(), 1);
        assert_eq!(c.voices[0].id, "dana");
        assert!(c.voices[0].enabled);
    }

    #[test]
    fn garbage_file_gives_defaults() {
        let d = dir("garbage");
        fs::write(d.join("voices.json"), b"\xff not json").unwrap();
        assert_eq!(load(&d).voices.len(), 2);
    }

    #[test]
    fn empty_list_stays_empty() {
        let d = dir("empty");
        fs::write(d.join("voices.json"), r#"{"voices":[]}"#).unwrap();
        assert!(load(&d).voices.is_empty());
    }

    #[test]
    fn save_then_load_round_trips() {
        let d = dir("save").join("not-yet-there");
        let mut c = load(&d);
        c.voices[0].name = "נועה".into();
        c.voices[1].enabled = false;
        save(&d, &c).unwrap();
        save(&d, &c).unwrap(); // replacing an existing file works too
        assert_eq!(load(&d).voices, c.voices);
    }
}
