use std::path::PathBuf;

pub const SAMPLE_RATE: u32 = 22050;

/// Runtime configuration for the TTS engine.
#[derive(Debug, Clone)]
pub struct TTSConfig {
    /// Directory containing model.onnx and model.config.json.
    pub onnx_dir: PathBuf,
    /// Fade duration in seconds for fade-in/out.
    pub fade_duration: f32,
    /// Number of intra-op threads for ONNX Runtime.
    pub threads: usize,
    /// Device/EP to use: "auto", "cpu", "cuda", "directml", "openvino".
    pub device: String,
}

impl TTSConfig {
    /// Create a config with sensible defaults; only `onnx_dir` is required.
    pub fn new(onnx_dir: impl Into<PathBuf>) -> Self {
        Self {
            onnx_dir: onnx_dir.into(),
            fade_duration: 0.01,
            threads: 4,
            device: "auto".to_string(),
        }
    }
}
