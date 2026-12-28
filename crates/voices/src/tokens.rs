//! Mirrors the catalog into registry keys that SAPI opens as voice tokens.

use windows::core::Result;
use windows_registry::CURRENT_USER;

use crate::{Catalog, Gender};

pub const ROOT: &str = r"Software\BlueTTS\Voices";

/// Makes `HKCU\<root>` hold exactly one token key per enabled voice.
/// The class of the voice engine in `bluetts_sapi.dll`, without braces.
pub const ENGINE_CLSID: &str = "C8711049-BCA1-47EB-BFA0-A5D626E74FED";

pub fn sync(c: &Catalog, root: &str, engine_clsid: &str) -> Result<()> {
    let tokens = CURRENT_USER.create(root)?;
    let enabled: Vec<_> = c.voices.iter().filter(|v| v.enabled).collect();
    let stale: Vec<String> = tokens
        .keys()?
        .filter(|name| !enabled.iter().any(|v| v.id.eq_ignore_ascii_case(name)))
        .collect();
    for name in stale {
        tokens.remove_tree(&name)?;
    }
    for voice in enabled {
        let name = format!("BlueTTS {}", voice.name);
        let key = tokens.create(&voice.id)?;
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
        // he, en-US, de, es, it, ru
        attributes.set_string("Language", "40D;409;407;40A;410;419")?;
    }
    Ok(())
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
}
