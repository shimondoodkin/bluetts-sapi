//! The voice catalog, `voices.json` in the data folder.

use std::{
    fs,
    io::{self, Write},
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

impl Catalog {
    /// The enabled voice a token id names. `noa@de` is Noa, reading Latin text
    /// as German.
    pub fn speaking(&self, token_id: &str) -> Option<Voice> {
        let (id, language) = match token_id.split_once('@') {
            Some((id, language)) => (id, Some(language)),
            None => (token_id, None),
        };
        let mut voice = self.voices.iter().find(|v| v.enabled && v.id == id)?.clone();
        if let Some(language @ ("en" | "de" | "es" | "it")) = language {
            voice.latin_lang = language.into();
        }
        Some(voice)
    }
}

/// `BLUETTS_SAPI_HOME`, else `%LOCALAPPDATA%\BlueTTS-SAPI`.
pub fn home() -> PathBuf {
    match std::env::var_os("BLUETTS_SAPI_HOME") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("BlueTTS-SAPI"),
    }
}

/// The voices that come with the models: id, name, gender.
pub const BUILT_IN: [(&str, &str, Gender); 15] = {
    use Gender::{Female as F, Male as M};
    [
        ("noa", "Noa", F),
        ("adam", "Adam", M),
        ("lily", "Lily", F),
        ("maya", "Maya", F),
        ("emma", "Emma", F),
        ("sara", "Sara", F),
        ("shira", "Shira", F),
        ("tamar", "Tamar", F),
        ("yael", "Yael", F),
        ("daniel", "Daniel", M),
        ("ariel", "Ariel", M),
        ("david", "David", M),
        ("ethan", "Ethan", M),
        ("jonathan", "Jonathan", M),
        ("michael", "Michael", M),
    ]
};

pub fn is_built_in(id: &str) -> bool {
    BUILT_IN.iter().any(|(b, ..)| b.eq_ignore_ascii_case(id))
}

fn built_in((id, name, gender): (&str, &str, Gender)) -> Voice {
    Voice {
        id: id.into(),
        name: name.into(),
        gender,
        file: format!("{id}.json"),
        // Two to begin with; the user switches others on.
        enabled: false,
        speed: 1.0,
        latin_lang: english(),
    }
}

fn defaults() -> Catalog {
    let voices = BUILT_IN.into_iter().map(|v| Voice { enabled: matches!(v.0, "noa" | "adam"), ..built_in(v) });
    Catalog { voices: voices.collect() }
}

/// The id names a registry key and the file a file in the voices folder.
fn usable(v: &Voice) -> bool {
    let plain = |s: &str| !s.is_empty() && !s.contains(['\\', '/', ':', '\0']) && s != "." && s != "..";
    plain(&v.id) && plain(&v.file)
}

/// The catalog, and whether all of the file is in it, so that saving it loses
/// nothing. A missing file is the default catalog; a file that is there but
/// cannot be read is an error. An entry that cannot be used is left out, and
/// every built-in voice is always listed.
pub fn open(home: &Path) -> io::Result<(Catalog, bool)> {
    #[derive(Deserialize)]
    struct Raw {
        voices: Vec<serde_json::Value>,
    }
    let bytes = match fs::read(home.join("voices.json")) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((defaults(), true)),
        Err(e) => return Err(e),
    };
    let Ok(raw) = serde_json::from_slice::<Raw>(&bytes) else { return Ok((defaults(), false)) };
    let entries = raw.voices.len();
    let mut voices: Vec<Voice> = raw
        .voices
        .into_iter()
        .filter_map(|v| serde_json::from_value::<Voice>(v).ok())
        .filter(usable)
        .collect();
    let whole = voices.len() == entries;
    for v in BUILT_IN {
        if !voices.iter().any(|saved| saved.id.eq_ignore_ascii_case(v.0)) {
            voices.push(built_in(v));
        }
    }
    Ok((Catalog { voices }, whole))
}

/// [`open`] for readers: never fails, an unreadable file is the default.
pub fn load(home: &Path) -> Catalog {
    open(home).map_or_else(|_| defaults(), |(catalog, _)| catalog)
}

pub fn save(home: &Path, c: &Catalog) -> io::Result<()> {
    write_whole(&home.join("voices.json"), &serde_json::to_vec_pretty(c)?)
}

/// Writes beside the file and renames over it, so readers see a whole file,
/// also after a power cut.
pub fn write_whole(file: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut temp = file.as_os_str().to_owned();
    temp.push(format!(".{}", std::process::id()));
    let mut out = fs::File::create(&temp)?;
    out.write_all(bytes)?;
    out.sync_all()?;
    drop(out);
    fs::rename(&temp, file)
}

/// Copies a file that is about to be replaced to `<name>.bad`, `<name>.bad2`
/// and so on, never over an earlier copy. The same contents are kept once.
pub fn keep_aside(file: &Path) -> io::Result<PathBuf> {
    let bytes = fs::read(file)?;
    let mut n = 1;
    loop {
        let mut name = file.as_os_str().to_owned();
        name.push(if n == 1 { ".bad".to_owned() } else { format!(".bad{n}") });
        let aside = PathBuf::from(name);
        match fs::read(&aside) {
            Ok(kept) if kept == bytes => return Ok(aside),
            Ok(_) => n += 1,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                fs::write(&aside, &bytes)?;
                return Ok(aside);
            }
            Err(e) => return Err(e),
        }
    }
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
    fn a_new_catalog_has_every_built_in_voice_with_two_on() {
        let c = load(&dir("builtin"));
        assert_eq!(c.voices.len(), 15);
        let on: Vec<_> = c.voices.iter().filter(|v| v.enabled).map(|v| v.id.as_str()).collect();
        assert_eq!(on, ["noa", "adam"]);
    }

    #[test]
    fn a_saved_catalog_keeps_its_choices_and_gains_missing_built_ins() {
        let home = dir("gains");
        let mut c = load(&home);
        c.voices.retain(|v| v.id == "noa");
        c.voices[0].enabled = false;
        save(&home, &c).unwrap();
        let again = load(&home);
        assert_eq!(again.voices.len(), 15);
        assert!(!again.voices.iter().find(|v| v.id == "noa").unwrap().enabled);
        assert!(!again.voices.iter().find(|v| v.id == "lily").unwrap().enabled);
    }

    #[test]
    fn missing_catalog_gives_noa_and_adam() {
        let mut c = load(&dir("missing"));
        c.voices.retain(|v| v.enabled);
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
        let mut c = load(&d);
        c.voices.retain(|v| !is_built_in(&v.id));
        assert_eq!(c.voices.len(), 1);
        assert_eq!(c.voices[0].id, "dana");
        assert!(c.voices[0].enabled);
    }

    #[test]
    fn garbage_file_gives_defaults() {
        let d = dir("garbage");
        fs::write(d.join("voices.json"), b"\xff not json").unwrap();
        assert_eq!(load(&d), defaults());
    }

    #[test]
    fn an_empty_list_switches_nothing_on() {
        let d = dir("empty");
        fs::write(d.join("voices.json"), r#"{"voices":[]}"#).unwrap();
        assert!(load(&d).voices.iter().all(|v| !v.enabled));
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

    #[test]
    fn a_language_token_finds_its_voice_and_reads_latin_text_in_that_language() {
        let catalog = defaults();
        let found = |id| catalog.speaking(id).map(|v| (v.id, v.latin_lang));
        let noa = |lang: &str| Some(("noa".to_string(), lang.to_string()));
        assert_eq!(found("noa"), noa("en"));
        assert_eq!(found("noa@de"), noa("de"));
        // Russian and Hebrew are known by their letters; Latin text stays as set.
        assert_eq!(found("noa@ru"), noa("en"));
        assert_eq!(found("lily@de"), None, "a voice that is off");
        assert_eq!(found("nobody"), None);
    }
}
