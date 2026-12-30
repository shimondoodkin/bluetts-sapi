//! The voice list SAPI asks for: one token per enabled voice, built each time
//! from the catalog. Nothing here starts the helper.

use bluetts_voices::{Catalog, tokens};
use windows::Win32::Media::Speech::{
    IEnumSpObjectTokens, ISpObjectToken, ISpObjectTokenEnumBuilder, SpObjectToken,
    SpObjectTokenEnum,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{HSTRING, Interface, PCWSTR, Result};

use crate::com::ENGINE_CLSID_STR;

/// The installed voices. A voice that cannot be opened is left out: SAPI's
/// whole voice list breaks if an enumerator fails.
pub fn voices() -> Result<IEnumSpObjectTokens> {
    build(&bluetts_voices::load(&bluetts_voices::home()), tokens::ROOT)
        .or_else(|_| build(&Catalog::default(), tokens::ROOT))
}

/// The list Chrome, Edge and other Chromium programs read.
pub fn voices_per_language() -> Result<IEnumSpObjectTokens> {
    build_per_language(&bluetts_voices::load(&bluetts_voices::home()), tokens::PER_LANGUAGE_ROOT)
        .or_else(|_| build_per_language(&Catalog::default(), tokens::PER_LANGUAGE_ROOT))
}

pub fn build(catalog: &Catalog, root: &str) -> Result<IEnumSpObjectTokens> {
    // A failed sync (a read-only registry) still lists the keys that exist.
    let _ = tokens::sync(catalog, root, &format!("{{{ENGINE_CLSID_STR}}}"));
    list(root, catalog.voices.iter().filter(|v| v.enabled).map(|v| v.id.clone()))
}

pub fn build_per_language(catalog: &Catalog, root: &str) -> Result<IEnumSpObjectTokens> {
    let _ = tokens::sync_per_language(catalog, root, &format!("{{{ENGINE_CLSID_STR}}}"));
    list(root, catalog.voices.iter().filter(|v| v.enabled).flat_map(|v| tokens::token_ids(&v.id)))
}

fn list(root: &str, ids: impl Iterator<Item = String>) -> Result<IEnumSpObjectTokens> {
    unsafe {
        let builder: ISpObjectTokenEnumBuilder =
            CoCreateInstance(&SpObjectTokenEnum, None, CLSCTX_INPROC_SERVER)?;
        builder.SetAttribs(PCWSTR::null(), PCWSTR::null())?;
        for id in ids {
            if let Ok(token) = open(&format!(r"HKEY_CURRENT_USER\{root}\{id}")) {
                builder.AddTokens(1, &Some(token))?;
            }
        }
        builder.cast()
    }
}

unsafe fn open(id: &str) -> Result<ISpObjectToken> {
    unsafe {
        let token: ISpObjectToken = CoCreateInstance(&SpObjectToken, None, CLSCTX_INPROC_SERVER)?;
        token.SetId(PCWSTR::null(), &HSTRING::from(id), false)?;
        Ok(token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bluetts_voices::{Catalog, Gender, Voice};
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
    use windows_registry::CURRENT_USER;

    struct Root(String);
    impl Root {
        fn new(name: &str) -> Self {
            Root(format!(r"Software\BlueTTS\Test{}-{name}", std::process::id()))
        }
    }
    impl Drop for Root {
        fn drop(&mut self) {
            let _ = CURRENT_USER.remove_tree(&self.0);
        }
    }

    fn voice(id: &str, enabled: bool) -> Voice {
        Voice {
            id: id.into(),
            name: format!("V {id}"),
            gender: Gender::Male,
            file: format!("{id}.json"),
            enabled,
            speed: 1.0,
            latin_lang: "en".into(),
        }
    }

    unsafe fn take(p: windows_core::PWSTR) -> String {
        let s = unsafe { p.to_string() }.unwrap();
        unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
        s
    }

    #[test]
    fn lists_a_token_per_enabled_voice() {
        let root = Root::new("list");
        let catalog = Catalog { voices: vec![voice("on", true), voice("off", false)] };
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let voices = build(&catalog, &root.0).unwrap();
            let mut count = 0;
            voices.GetCount(&mut count).unwrap();
            assert_eq!(count, 1);
            let token = voices.Item(0).unwrap();
            assert_eq!(take(token.GetStringValue(None).unwrap()), "BlueTTS V on");
            assert!(take(token.GetId().unwrap()).ends_with(&format!(r"{}\on", root.0)));
        }
    }

    #[test]
    fn empty_catalog_gives_an_empty_list() {
        let root = Root::new("empty");
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let voices = build(&Catalog::default(), &root.0).unwrap();
            let mut count = 9;
            voices.GetCount(&mut count).unwrap();
            assert_eq!(count, 0);
        }
    }

    #[test]
    fn the_onecore_list_has_a_token_for_each_language() {
        let root = Root::new("onecore");
        let catalog = Catalog { voices: vec![voice("on", true), voice("off", false)] };
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let voices = build_per_language(&catalog, &root.0).unwrap();
            let mut count = 0;
            voices.GetCount(&mut count).unwrap();
            assert_eq!(count, 6);
            let token = voices.Item(1).unwrap();
            assert_eq!(take(token.GetStringValue(None).unwrap()), "BlueTTS V on (English)");
        }
    }
}
