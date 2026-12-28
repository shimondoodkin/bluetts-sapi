//! What the settings window does to the voices. Every change is saved to the
//! catalog and mirrored to the keys programs read, so none needs a restart.

use std::{
    fs,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use anyhow::{Context, Result, bail};
use blue_rs::clone::{Clip, READ_SECONDS, ReferenceEncoder, decode_audio_start, voice_payload};
use bluetts_voices::{Catalog, Gender, Voice, tokens};
use serde_json::{Value, json};

/// The languages Latin-script text can be read in.
pub const LATIN: [&str; 5] = ["en", "de", "es", "it", "ru"];

/// The largest recording that is opened at all.
const LARGEST: u64 = 100 * 1024 * 1024;

/// Makes the style of a voice, the contents of its file, from a recording.
pub trait Cloner: Send {
    fn style(&mut self, bytes: Vec<u8>, extension: Option<&str>) -> Result<Value>;
}

/// The bundle's reference encoder, loaded for the first voice added.
pub struct BlueCloner {
    models: PathBuf,
    encoder: Option<ReferenceEncoder>,
}

impl BlueCloner {
    pub fn new(models: PathBuf) -> Self {
        Self { models, encoder: None }
    }
}

impl Cloner for BlueCloner {
    fn style(&mut self, bytes: Vec<u8>, extension: Option<&str>) -> Result<Value> {
        let clip = recording(bytes, extension)?;
        let encoder = match &mut self.encoder {
            Some(encoder) => encoder,
            empty => {
                crate::init_ort()?;
                empty.insert(ReferenceEncoder::from_dir(&self.models)?)
            }
        };
        let style = encoder.style_from_clip(&clip)?;
        Ok(voice_payload(&style, json!({}), json!({})))
    }
}

/// The part of a recording the model reads: it takes about the first nine
/// seconds.
pub fn recording(bytes: Vec<u8>, extension: Option<&str>) -> Result<Clip> {
    let clip = decode_audio_start(bytes, extension, READ_SECONDS + 3.0)?;
    // Resampling to 44.1 kHz needs memory by the product of the two rates'
    // reduced terms: nothing for the usual rates, gigabytes for odd ones.
    let (mut common, mut rest) = (44_100u64, u64::from(clip.sample_rate));
    while rest != 0 {
        (common, rest) = (rest, common % rest);
    }
    let cost = (44_100 / common) * (u64::from(clip.sample_rate) / common);
    if cost > 200_000 {
        bail!("a recording at {} samples a second cannot be used; save it at 44100 or 48000", clip.sample_rate);
    }
    Ok(clip)
}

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

    /// Makes a voice from a recording and switches it on. Nothing is saved
    /// unless all of it works.
    pub fn add(&self, cloner: &mut dyn Cloner, recording: &Path, name: &str, gender: Gender) -> Result<Voice> {
        let name = usable_name(name)?;
        let size = fs::metadata(recording).with_context(|| format!("open {}", recording.display()))?.len();
        if size > LARGEST {
            bail!("the file is larger than 100 MB; cut about ten seconds out of it");
        }
        let bytes = fs::read(recording).with_context(|| format!("read {}", recording.display()))?;
        let extension = recording.extension().and_then(|e| e.to_str());
        // A damaged file must end in a message, not in silence.
        let style = catch_unwind(AssertUnwindSafe(|| cloner.style(bytes, extension)))
            .map_err(|_| anyhow::anyhow!("this recording cannot be read"))??;
        let folder = self.home.join("voices");
        fs::create_dir_all(&folder).context("make the voices folder")?;
        let mut voice = Voice {
            id: String::new(),
            name,
            gender,
            file: String::new(),
            enabled: true,
            speed: 1.0,
            latin_lang: "en".into(),
        };
        let added = self.change(|c| {
            voice.id = unused_id(c, &folder, &voice.name);
            voice.file = format!("{}.json", voice.id);
            fs::write(folder.join(&voice.file), serde_json::to_vec(&style)?).context("save the voice")?;
            c.voices.push(voice.clone());
            Ok(())
        });
        if let Err(e) = added {
            // Nothing lists the file, so it would only be left over.
            if !voice.file.is_empty() && !self.list().iter().any(|v| v.id == voice.id) {
                let _ = fs::remove_file(folder.join(&voice.file));
            }
            return Err(e);
        }
        Ok(voice)
    }

    /// Something about the voice list the user should know.
    pub fn notice(&self) -> Option<String> {
        match bluetts_voices::open(&self.home) {
            Ok((_, true)) => None,
            Ok((_, false)) => Some(format!(
                "Part of the voice list is damaged. A copy is kept in {} before anything is changed.",
                self.home.display()
            )),
            Err(e) => Some(format!("The voice list cannot be read: {e}")),
        }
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
        // A list that cannot be read now must not be replaced by the default.
        let (mut catalog, whole) = bluetts_voices::open(&self.home).context("cannot read the voice list")?;
        apply(&mut catalog)?;
        // What could not be understood is about to be written over.
        if !whole {
            bluetts_voices::keep_aside(&self.home.join("voices.json"))
                .context("keep a copy of the damaged voice list")?;
        }
        bluetts_voices::save(&self.home, &catalog).context("save the voice list")?;
        // The change is saved, and programs mirror the list again when they
        // next list voices, so this failing is not the change failing.
        if let Err(e) = tokens::sync(&catalog, &self.token_root, &format!("{{{}}}", tokens::ENGINE_CLSID)) {
            eprintln!("cannot tell programs about the voices yet: {e}");
        }
        Ok(())
    }
}

/// The name's ASCII letters and digits, numbered until no voice or voice file
/// has it.
fn unused_id(catalog: &Catalog, folder: &Path, name: &str) -> String {
    let plain: String =
        name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    let base = if plain.is_empty() { "voice".to_owned() } else { plain };
    let taken = |id: &str| {
        reserved(id) || bluetts_voices::is_built_in(id)
            || catalog.voices.iter().any(|v| v.id.eq_ignore_ascii_case(id))
            || folder.join(format!("{id}.json")).exists()
    };
    std::iter::once(base.clone())
        .chain((2..).map(|n| format!("{base}-{n}")))
        .find(|id| !taken(id))
        .expect("there is always another number")
}

/// Names Windows keeps for devices, whatever their extension.
fn reserved(id: &str) -> bool {
    let numbered = |p: &str| id.strip_prefix(p).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit());
    matches!(id, "con" | "prn" | "aux" | "nul") || numbered("com") || numbered("lpt")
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
