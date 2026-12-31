//! The BlueTTS helper: loads the models and speaks.

pub mod align;
pub mod lifetime;
pub mod modes;
pub mod panel;
pub mod preview;
pub mod router;
pub mod server;
pub mod settings;
pub mod speak;
pub mod speed;
pub mod take;
pub mod text;
pub mod worker;

use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

use anyhow::{Context, Result, anyhow};
use blue_rs::{
    BlueTts, SynthesisOptions, VoiceStyle,
    phonemize::{Language, Phonemizer},
};

/// Loads ONNX Runtime once: `BLUETTS_SAPI_ORT_DLL`, else `onnxruntime.dll` beside
/// the program. Never the one Windows ships, which is too old.
pub fn init_ort() -> Result<()> {
    init_ort_for(&modes::Mode::CpuInt8)
}

/// [`init_ort`] with the build the mode needs. A process holds one build, so
/// the first call decides: CUDA and OpenVINO have their own
/// (`BLUETTS_SAPI_CUDA_DLL`, `BLUETTS_SAPI_OPENVINO_DLL`, else under `runtimes` beside
/// the program).
pub fn init_ort_for(mode: &modes::Mode) -> Result<()> {
    static RESULT: OnceLock<Result<(), String>> = OnceLock::new();
    RESULT
        .get_or_init(|| {
            let (name, beside) = match mode {
                modes::Mode::Cuda => ("BLUETTS_SAPI_CUDA_DLL", r"runtimes\cuda\onnxruntime.dll"),
                modes::Mode::OpenVino => ("BLUETTS_SAPI_OPENVINO_DLL", r"runtimes\openvino\onnxruntime.dll"),
                _ => ("BLUETTS_SAPI_ORT_DLL", "onnxruntime.dll"),
            };
            let path = match bluetts_protocol::trusted_override(name) {
                Some(p) => PathBuf::from(p),
                None => std::env::current_exe()
                    .map_err(|e| e.to_string())?
                    .with_file_name(beside),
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
