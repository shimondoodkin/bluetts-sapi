//! What the settings window does to the voices. Every change is saved to the
//! catalog and mirrored to the keys programs read, so none needs a restart.

use std::{
    fs,
    path::PathBuf,
    sync::{Mutex, PoisonError},
};

use anyhow::{Context, Result, bail};
use bluetts_voices::{Catalog, Voice, tokens};

/// The languages Latin-script text can be read in.
pub const LATIN: [&str; 5] = ["en", "de", "es", "it", "ru"];

pub struct Panel {
    home: PathBuf,
    token_root: String,
    /// One change at a time, so none is lost to another.
    changing: Mutex<()>,
}

impl Panel {
    pub fn new(home: PathBuf, token_root: String) -> Self {
        Self { home, token_root, changing: Mutex::new(()) }
    }

    pub fn list(&self) -> Vec<Voice> {
        bluetts_voices::load(&self.home).voices
    }

    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<()> {
        self.edit(id, |v| v.enabled = enabled)
    }

    pub fn rename(&self, id: &str, name: &str) -> Result<()> {
        let name = usable_name(name)?;
        self.edit(id, |v| v.name = name)
    }

    pub fn set_speed(&self, id: &str, speed: f32) -> Result<()> {
        let speed = if speed.is_nan() { 1.0 } else { speed.clamp(0.5, 2.0) };
        self.edit(id, |v| v.speed = speed)
    }

    pub fn set_latin(&self, id: &str, lang: &str) -> Result<()> {
        if !LATIN.contains(&lang) {
            bail!("Latin text cannot be read in {lang:?}");
        }
        self.edit(id, |v| v.latin_lang = lang.into())
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        if bluetts_voices::is_built_in(id) {
            bail!("a built-in voice can be switched off, not deleted");
        }
        let mut file = None;
        self.change(|c| {
            let at = c.voices.iter().position(|v| v.id == id).context("there is no such voice")?;
            file = Some(c.voices.remove(at).file);
            Ok(())
        })?;
        if let Some(file) = file {
            let path = self.home.join("voices").join(file);
            if path.is_file() {
                fs::remove_file(&path).with_context(|| format!("delete {}", path.display()))?;
            }
        }
        Ok(())
    }

    fn edit(&self, id: &str, apply: impl FnOnce(&mut Voice)) -> Result<()> {
        self.change(|c| {
            apply(c.voices.iter_mut().find(|v| v.id == id).context("there is no such voice")?);
            Ok(())
        })
    }

    fn change(&self, apply: impl FnOnce(&mut Catalog) -> Result<()>) -> Result<()> {
        let _one = self.changing.lock().unwrap_or_else(PoisonError::into_inner);
        let mut catalog = bluetts_voices::load(&self.home);
        apply(&mut catalog)?;
        // What could not be read is about to be written over.
        if !bluetts_voices::whole(&self.home) {
            fs::copy(self.home.join("voices.json"), self.home.join("voices.json.bad"))
                .context("keep a copy of the damaged voice list")?;
        }
        bluetts_voices::save(&self.home, &catalog).context("save the voice list")?;
        tokens::sync(&catalog, &self.token_root, &format!("{{{}}}", tokens::ENGINE_CLSID))
            .context("tell programs about the voices")
    }
}

/// A name a voice can be given: it becomes a registry value.
pub(crate) fn usable_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        bail!("a voice needs a name");
    }
    if name.chars().count() > 60 || name.chars().any(char::is_control) {
        bail!("use a name of up to 60 ordinary characters");
    }
    Ok(name.into())
}
