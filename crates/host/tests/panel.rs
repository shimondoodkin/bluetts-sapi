use std::{fs, path::PathBuf};

use bluetts_host::panel::{Cloner, Panel, recording};
use bluetts_voices::{Gender, Voice};
use windows_registry::CURRENT_USER;

/// A data folder and a token key of the test's own.
struct Fixture {
    home: PathBuf,
    root: String,
    panel: Panel,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let home = std::env::temp_dir().join(format!("bluetts-panel-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        let root = format!(r"Software\BlueTTS\Test{}-{name}", std::process::id());
        let panel = Panel::new(home.clone(), root.clone());
        Fixture { home, root, panel }
    }

    fn voice(&self, id: &str) -> Voice {
        self.panel.list().into_iter().find(|v| v.id == id).unwrap()
    }

    /// The name programs see, if the voice is listed for them.
    fn token(&self, id: &str) -> Option<String> {
        CURRENT_USER.open(format!(r"{}\{id}", self.root)).ok()?.get_string("").ok()
    }

    /// A voice as `add` leaves it.
    fn cloned(&self, id: &str) -> PathBuf {
        let file = self.home.join("voices").join(format!("{id}.json"));
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "{}").unwrap();
        let mut c = bluetts_voices::load(&self.home);
        c.voices.push(Voice {
            id: id.into(),
            name: id.into(),
            gender: Gender::Male,
            file: format!("{id}.json"),
            enabled: true,
            speed: 1.0,
            latin_lang: "en".into(),
        });
        bluetts_voices::save(&self.home, &c).unwrap();
        file
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = CURRENT_USER.remove_tree(&self.root);
        let _ = fs::remove_dir_all(&self.home);
    }
}

#[test]
fn switching_a_voice_on_lists_it_for_programs() {
    let f = Fixture::new("on");
    f.panel.set_enabled("lily", true).unwrap();
    assert!(f.voice("lily").enabled);
    assert_eq!(f.token("lily").as_deref(), Some("BlueTTS Lily"));
    f.panel.set_enabled("lily", false).unwrap();
    assert_eq!(f.token("lily"), None);
}

#[test]
fn renaming_keeps_the_id() {
    let f = Fixture::new("rename");
    f.panel.rename("noa", "  נועה ").unwrap();
    assert_eq!(f.voice("noa").name, "נועה");
    assert_eq!(f.token("noa").as_deref(), Some("BlueTTS נועה"));
}

#[test]
fn a_built_in_voice_cannot_be_deleted() {
    let f = Fixture::new("builtin");
    let e = f.panel.delete("noa").unwrap_err();
    assert!(e.to_string().contains("built-in"), "{e}");
    assert!(f.voice("noa").enabled);
}

#[test]
fn deleting_a_cloned_voice_removes_file_and_token() {
    let f = Fixture::new("delete");
    let file = f.cloned("dana");
    f.panel.set_enabled("dana", true).unwrap();
    f.panel.delete("dana").unwrap();
    assert!(!file.exists());
    assert!(f.panel.list().iter().all(|v| v.id != "dana"));
    assert_eq!(f.token("dana"), None);
}

#[test]
fn speed_is_kept_within_bounds() {
    let f = Fixture::new("speed");
    for (asked, kept) in [(9.0, 2.0), (0.0, 0.5), (f32::NAN, 1.0), (1.25, 1.25)] {
        f.panel.set_speed("noa", asked).unwrap();
        assert_eq!(f.voice("noa").speed, kept, "{asked}");
    }
}

#[test]
fn empty_names_are_refused() {
    let f = Fixture::new("empty");
    assert!(f.panel.rename("noa", "  ").is_err());
    assert!(f.panel.rename("noa", "a\0b").is_err());
    assert_eq!(f.voice("noa").name, "Noa");
}

#[test]
fn unknown_latin_language_is_refused() {
    let f = Fixture::new("latin");
    assert!(f.panel.set_latin("noa", "he").is_err());
    assert!(f.panel.set_latin("noa", "xx").is_err());
    f.panel.set_latin("noa", "de").unwrap();
    assert_eq!(f.voice("noa").latin_lang, "de");
    assert!(f.panel.set_latin("nobody", "de").is_err());
}

#[test]
fn a_damaged_catalog_is_kept_before_saving() {
    let f = Fixture::new("damaged");
    fs::write(f.home.join("voices.json"), "{ oops").unwrap();
    f.panel.set_enabled("lily", true).unwrap();
    assert_eq!(fs::read_to_string(f.home.join("voices.json.bad")).unwrap(), "{ oops");
    assert!(f.voice("lily").enabled);
}

/// Stands for the reference encoder.
struct Fake {
    fail: bool,
    calls: u32,
}

impl Cloner for Fake {
    fn style(&mut self, bytes: Vec<u8>, extension: Option<&str>) -> anyhow::Result<serde_json::Value> {
        self.calls += 1;
        if self.fail {
            anyhow::bail!("this file is not audio");
        }
        assert_eq!((bytes.as_slice(), extension), (b"sound".as_slice(), Some("wav")));
        Ok(serde_json::json!({ "made": self.calls }))
    }
}

const WORKS: Fake = Fake { fail: false, calls: 0 };

impl Fixture {
    fn recording(&self) -> PathBuf {
        let file = self.home.join("me.wav");
        fs::write(&file, "sound").unwrap();
        file
    }
}

#[test]
fn a_hebrew_name_gets_a_safe_id() {
    let f = Fixture::new("hebrew");
    let voice = f.panel.add(&mut { WORKS }, &f.recording(), " נועה שלי ", Gender::Female).unwrap();
    assert_eq!((voice.id.as_str(), voice.name.as_str()), ("voice", "נועה שלי"));
    assert_eq!(voice.file, "voice.json");
    assert!(voice.enabled);
    assert_eq!(f.voice("voice"), voice);
    assert_eq!(f.token("voice").as_deref(), Some("BlueTTS נועה שלי"));
    let style = fs::read_to_string(f.home.join("voices").join("voice.json")).unwrap();
    assert_eq!(style, r#"{"made":1}"#);
}

#[test]
fn the_same_name_twice_gives_two_voices() {
    let f = Fixture::new("twice");
    let mut cloner = WORKS;
    let ids: Vec<String> = (0..2)
        .map(|_| f.panel.add(&mut cloner, &f.recording(), "Dana", Gender::Female).unwrap().id)
        .collect();
    assert_eq!(ids, ["dana", "dana-2"]);
    assert!(f.token("dana").is_some() && f.token("dana-2").is_some());
}

#[test]
fn a_name_like_a_built_in_does_not_replace_it() {
    let f = Fixture::new("noa");
    let voice = f.panel.add(&mut { WORKS }, &f.recording(), "Noa", Gender::Female).unwrap();
    assert_eq!(voice.id, "noa-2");
    assert_eq!(f.voice("noa").file, "noa.json");
}

#[test]
fn a_failed_recording_saves_nothing() {
    let f = Fixture::new("failed");
    let before = f.panel.list();
    let e = f.panel.add(&mut Fake { fail: true, calls: 0 }, &f.recording(), "Dana", Gender::Male).unwrap_err();
    assert!(format!("{e:#}").contains("not audio"), "{e:#}");
    assert_eq!(f.panel.list(), before);
    assert!(!f.home.join("voices").join("dana.json").exists());
    assert!(!f.home.join("voices.json").exists());
}

#[test]
fn a_huge_file_is_refused_before_it_is_read() {
    let f = Fixture::new("huge");
    let file = f.home.join("huge.wav");
    fs::File::create(&file).unwrap().set_len(101 * 1024 * 1024).unwrap();
    let mut cloner = WORKS;
    let e = f.panel.add(&mut cloner, &file, "Dana", Gender::Male).unwrap_err();
    assert!(e.to_string().contains("100 MB"), "{e}");
    assert_eq!(cloner.calls, 0);
}

fn silence(rate: u32, seconds: u32) -> Vec<u8> {
    let data = rate * seconds * 2;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + data).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(rate.to_le_bytes());
    wav.extend((rate * 2).to_le_bytes());
    wav.extend(b"\x02\0\x10\0data");
    wav.extend(data.to_le_bytes());
    wav.resize(wav.len() + data as usize, 0);
    wav
}

#[test]
fn only_the_start_of_a_long_recording_is_decoded() {
    let clip = recording(silence(8_000, 600), Some("wav")).unwrap();
    let seconds = clip.samples.len() as f64 / 8_000.0;
    assert!((9.0..14.0).contains(&seconds), "{seconds}");
    assert!(clip.samples.capacity() < 8_000 * 60, "the whole file was held: {}", clip.samples.capacity());
}

#[test]
fn a_sample_rate_that_would_take_gigabytes_is_refused() {
    let e = recording(silence(44_101, 2), Some("wav")).unwrap_err();
    assert!(e.to_string().contains("44101"), "{e}");
    assert!(recording(silence(48_000, 2), Some("wav")).is_ok());
}

struct Crashes;

impl Cloner for Crashes {
    fn style(&mut self, _: Vec<u8>, _: Option<&str>) -> anyhow::Result<serde_json::Value> {
        panic!("decoder bug")
    }
}

#[test]
fn a_recording_that_crashes_the_reader_gives_a_message() {
    let f = Fixture::new("crash");
    let e = f.panel.add(&mut Crashes, &f.recording(), "Dana", Gender::Male).unwrap_err();
    assert!(e.to_string().contains("cannot be read"), "{e}");
    assert!(!f.home.join("voices.json").exists());
}

#[test]
fn a_list_that_cannot_be_read_is_not_written_over() {
    use std::os::windows::fs::OpenOptionsExt;
    let f = Fixture::new("locked");
    f.cloned("dana");
    let list = f.home.join("voices.json");
    let before = fs::read(&list).unwrap();
    let held = fs::OpenOptions::new().read(true).share_mode(0).open(&list).unwrap();
    let e = f.panel.set_enabled("lily", true).unwrap_err();
    assert!(format!("{e:#}").contains("read the voice list"), "{e:#}");
    drop(held);
    assert_eq!(fs::read(&list).unwrap(), before);
}

#[test]
fn a_voice_is_added_even_if_programs_cannot_be_told_yet() {
    let f = Fixture::new("untold");
    // A key name too long to make, so telling programs fails.
    let panel = Panel::new(f.home.clone(), format!(r"Software\BlueTTS\{}", "x".repeat(300)));
    let voice = panel.add(&mut { WORKS }, &f.recording(), "Dana", Gender::Male).unwrap();
    assert!(panel.list().contains(&voice));
}

#[test]
fn a_name_windows_reserves_gets_another_file_name() {
    let f = Fixture::new("reserved");
    for name in ["Nul", "con", "LPT1"] {
        let voice = f.panel.add(&mut { WORKS }, &f.recording(), name, Gender::Male).unwrap();
        assert_eq!(voice.id, format!("{}-2", name.to_ascii_lowercase()));
    }
}

#[test]
fn every_damaged_list_keeps_its_own_copy() {
    let f = Fixture::new("twice-damaged");
    for bytes in ["{ first", "{ second"] {
        fs::write(f.home.join("voices.json"), bytes).unwrap();
        f.panel.set_enabled("lily", true).unwrap();
    }
    assert_eq!(fs::read_to_string(f.home.join("voices.json.bad")).unwrap(), "{ first");
    assert_eq!(fs::read_to_string(f.home.join("voices.json.bad2")).unwrap(), "{ second");
}

#[test]
fn a_damaged_list_is_mentioned() {
    let f = Fixture::new("notice");
    assert_eq!(f.panel.notice(), None);
    fs::write(f.home.join("voices.json"), "{ oops").unwrap();
    assert!(f.panel.notice().unwrap().contains("damaged"));
}

#[test]
fn unreadable_audio_is_said_plainly() {
    let e = recording(b"not audio at all".to_vec(), Some("wav")).unwrap_err();
    assert!(!e.to_string().contains("MamboTTS"), "{e}");
}
