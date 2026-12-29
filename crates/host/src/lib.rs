//! The BlueTTS helper: loads the models and speaks.

pub mod align;
pub mod lifetime;
pub mod modes;
pub mod panel;
pub mod preview;
pub mod server;
pub mod settings;
pub mod speak;
pub mod take;
pub mod text;

use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

use anyhow::{Context, Result, anyhow};
use blue_rs::{
    BlueTts, SynthesisOptions, VoiceStyle,
    phonemize::{Language, Phonemizer},
};

/// Loads ONNX Runtime once: `BLUETTS_ORT_DLL`, else `onnxruntime.dll` beside
/// the program. Never the one Windows ships, which is too old.
pub fn init_ort() -> Result<()> {
    static RESULT: OnceLock<Result<(), String>> = OnceLock::new();
    RESULT
        .get_or_init(|| {
            let path = match bluetts_protocol::trusted_override("BLUETTS_ORT_DLL") {
                Some(p) => PathBuf::from(p),
                None => std::env::current_exe()
                    .map_err(|e| e.to_string())?
                    .with_file_name("onnxruntime.dll"),
            };
            ort::init_from(&path)
                .map_err(|e| format!("load {}: {e}", path.display()))?
                .commit();
            Ok(())
        })
        .clone()
        .map_err(|e| anyhow!(e))
}

/// Speaks `text` once with the voice "noa", loading everything. For tests of
/// an installed model folder.
pub fn smoke(models: &Path, lang: &str, text: &str) -> Result<Vec<f32>> {
    init_ort()?;
    let language = Language::try_from(lang)?;
    let mut tts = BlueTts::from_dir(models).context("load model")?;
    let mut phonemizer = Phonemizer::open(
        Some(models.join("renikud-plus.onnx")),
        Some(models.join("polyg2p")),
        language,
    )
    .context("load front end")?;
    let style = VoiceStyle::from_json(models.join("voices/noa.json"))?;
    tts.synthesize_text_streaming(
        &mut phonemizer,
        text,
        &style,
        SynthesisOptions { lang: language.code().to_owned(), ..Default::default() },
        |_| Ok(()),
    )
}
