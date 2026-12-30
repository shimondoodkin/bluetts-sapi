//! Mirrors the catalog into registry keys that SAPI opens as voice tokens.

use windows::core::Result;
use windows_registry::CURRENT_USER;

use crate::{Catalog, Gender};

pub const ROOT: &str = r"Software\BlueTTS\Voices";

/// Where the tokens with one language each live.
pub const PER_LANGUAGE_ROOT: &str = r"Software\BlueTTS\LanguageVoices";

/// The class of the voice engine in `bluetts_sapi.dll`, without braces.
pub const ENGINE_CLSID: &str = "C8711049-BCA1-47EB-BFA0-A5D626E74FED";

/// Token id suffix, the language as SAPI writes it, its name. Hebrew comes
/// first and keeps the voice's own id and name.
const LANGUAGES: [(&str, &str, &str); 6] = [
    ("", "40D", ""),
    ("@en", "409", " (English)"),
    ("@de", "407", " (German)"),
    ("@es", "C0A", " (Spanish)"),
    ("@it", "410", " (Italian)"),
    ("@ru", "419", " (Russian)"),
];

/// Makes `HKCU\<root>` hold exactly one token key per enabled voice.
pub fn sync(c: &Catalog, root: &str, engine_clsid: &str) -> Result<()> {
    // he, en-US, de, es, it, ru
    write(c, root, engine_clsid, &[("", "40D;409;407;40A;410;419", "")])
}

/// The same with a token for every voice in every language, for programs built
/// on Chromium: they read only one language from a token.
pub fn sync_per_language(c: &Catalog, root: &str, engine_clsid: &str) -> Result<()> {
    write(c, root, engine_clsid, &LANGUAGES)
}

fn write(c: &Catalog, root: &str, engine_clsid: &str, languages: &[(&str, &str, &str)]) -> Result<()> {
    let tokens = CURRENT_USER.create(root)?;
    let wanted: Vec<_> = c
        .voices
        .iter()
        .filter(|v| v.enabled)
        .flat_map(|v| languages.iter().map(move |l| (format!("{}{}", v.id, l.0), v, l)))
        .collect();
    let stale: Vec<String> = tokens
        .keys()?
        .filter(|name| !wanted.iter().any(|(id, ..)| id.eq_ignore_ascii_case(name)))
        .collect();
    for name in stale {
        tokens.remove_tree(&name)?;
    }
    for (id, voice, (_, language, suffix)) in wanted {
        let name = format!("BlueTTS {}{suffix}", voice.name);
        let key = tokens.create(&id)?;
        key.set_string("", &name)?;
        key.set_string("CLSID", engine_clsid)?;
        let attributes = key.create("Attributes")?;
        attributes.set_string("Name", &name)?;
        attributes.set_string(
            "Gender",
            match voice.gender {
                Gender::Female => "Female",
                Gender::Male => "Male",
            },
        )?;
        attributes.set_string("Age", "Adult")?;
        attributes.set_string("Vendor", "BlueTTS")?;
        attributes.set_string("Language", language)?;
    }
    Ok(())
}

/// Every language a token can name, in the order they are listed.
pub fn token_ids(voice_id: &str) -> impl Iterator<Item = String> + '_ {
    LANGUAGES.iter().map(move |l| format!("{voice_id}{}", l.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, Gender, Voice};
    use windows_registry::CURRENT_USER;

    struct Root(String);
    impl Drop for Root {
        fn drop(&mut self) {
            let _ = CURRENT_USER.remove_tree(&self.0);
        }
    }

    fn voice(id: &str, enabled: bool) -> Voice {
        Voice {
            id: id.into(),
            name: format!("V {id}"),
            gender: Gender::Female,
            file: format!("{id}.json"),
            enabled,
            speed: 1.0,
            latin_lang: "en".into(),
        }
    }

    #[test]
    fn sync_writes_enabled_only_and_removes_stale() {
        let root = Root(format!(r"Software\BlueTTS\Test{}", std::process::id()));
        CURRENT_USER.create(format!(r"{}\gone\Attributes", root.0)).unwrap();
        let catalog = Catalog { voices: vec![voice("on", true), voice("off", false)] };

        sync(&catalog, &root.0, "{CLSID}").unwrap();

        let keys: Vec<String> = CURRENT_USER.open(&root.0).unwrap().keys().unwrap().collect();
        assert_eq!(keys, ["on"]);
        let key = CURRENT_USER.open(format!(r"{}\on", root.0)).unwrap();
        assert_eq!(key.get_string("").unwrap(), "BlueTTS V on");
        assert_eq!(key.get_string("CLSID").unwrap(), "{CLSID}");
        let attrs = key.open("Attributes").unwrap();
        for (name, value) in [
            ("Name", "BlueTTS V on"),
            ("Gender", "Female"),
            ("Age", "Adult"),
            ("Vendor", "BlueTTS"),
            ("Language", "40D;409;407;40A;410;419"),
        ] {
            assert_eq!(attrs.get_string(name).unwrap(), value, "{name}");
        }
    }

    #[test]
    fn per_language_sync_writes_one_token_for_each_language() {
        let root = Root(format!(r"Software\BlueTTS\Test{}-each", std::process::id()));
        CURRENT_USER.create(format!(r"{}\gone@en\Attributes", root.0)).unwrap();
        let catalog = Catalog { voices: vec![voice("on", true), voice("off", false)] };

        sync_per_language(&catalog, &root.0, "{CLSID}").unwrap();

        let tokens = CURRENT_USER.open(&root.0).unwrap();
        let mut keys: Vec<String> = tokens.keys().unwrap().collect();
        keys.sort();
        assert_eq!(keys, ["on", "on@de", "on@en", "on@es", "on@it", "on@ru"]);
        // Chromium reads one language from a token, so each has exactly one.
        for (id, name, language) in [
            ("on", "BlueTTS V on", "40D"),
            ("on@en", "BlueTTS V on (English)", "409"),
            ("on@de", "BlueTTS V on (German)", "407"),
            ("on@es", "BlueTTS V on (Spanish)", "C0A"),
            ("on@it", "BlueTTS V on (Italian)", "410"),
            ("on@ru", "BlueTTS V on (Russian)", "419"),
        ] {
            let key = tokens.open(id).unwrap();
            assert_eq!(key.get_string("").unwrap(), name);
            let attributes = key.open("Attributes").unwrap();
            assert_eq!(attributes.get_string("Name").unwrap(), name);
            assert_eq!(attributes.get_string("Language").unwrap(), language);
        }
    }
}
