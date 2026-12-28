use std::{fs, path::PathBuf};

use bluetts_host::panel::Panel;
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
