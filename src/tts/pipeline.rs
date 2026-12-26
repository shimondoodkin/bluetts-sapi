//! Main TTS inference pipeline — Piper VITS model.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Once;

use ndarray::{Array1, Array2};
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::Value;

use super::config::TTSConfig;

type BoxErr = Box<dyn std::error::Error + Send + Sync>;

// ---------------------------------------------------------------------------
// ORT initialisation (once per process)
// ---------------------------------------------------------------------------

static ORT_INIT: Once = Once::new();
static mut ORT_INIT_ERROR: Option<String> = None;

/// Pre-load onnxruntime.dll using LoadLibraryExW with LOAD_WITH_ALTERED_SEARCH_PATH.
///
/// This ensures that all implicit dependencies (vcruntime140.dll, msvcp140.dll, etc.)
/// are resolved from the DLL's own directory first, rather than from whatever is on
/// PATH. This prevents conflicts when the host process (e.g. Python with PyQt5) has
/// older/incompatible versions of these runtime DLLs on its search path.
///
/// The DLL remains loaded (reference count increases). When `ort` later calls
/// `LoadLibraryExW(path, NULL, 0)`, Windows returns the already-loaded module.
fn preload_ort_dll(dll_path: &std::path::Path) {
    if !dll_path.is_absolute() || !dll_path.exists() {
        return;
    }

    use windows::core::HSTRING;
    use windows::Win32::System::LibraryLoader::LoadLibraryExW;
    use windows::Win32::System::LibraryLoader::LOAD_LIBRARY_FLAGS;

    // First, force-load the correct VC++ runtime DLLs from system32.
    // Some host processes (e.g. Python with PyQt5) load OLDER/bundled versions
    // of msvcp140.dll from their own directories. If those are already loaded,
    // onnxruntime.dll's DllMain will fail (error 1114) because of version mismatch.
    // Loading from system32 explicitly ensures we have the system version.
    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x00000800;
    let sys_flags = LOAD_LIBRARY_FLAGS(LOAD_LIBRARY_SEARCH_SYSTEM32);
    for rt_dll in ["msvcp140.dll", "msvcp140_1.dll", "vcruntime140.dll", "vcruntime140_1.dll", "concrt140.dll"] {
        let h_rt = HSTRING::from(rt_dll);
        let _ = unsafe { LoadLibraryExW(&h_rt, None, sys_flags) };
    }

    // Now load onnxruntime.dll with LOAD_WITH_ALTERED_SEARCH_PATH so its
    // dependencies are resolved from ITS directory first.
    const LOAD_WITH_ALTERED_SEARCH_PATH: u32 = 0x00000008;
    let h = HSTRING::from(dll_path.as_os_str());
    let flags = LOAD_LIBRARY_FLAGS(LOAD_WITH_ALTERED_SEARCH_PATH);
    let result = unsafe { LoadLibraryExW(&h, None, flags) };
    match result {
        Ok(handle) => {
            log::info!(
                "Pre-loaded onnxruntime.dll with LOAD_WITH_ALTERED_SEARCH_PATH (handle={:?})",
                handle
            );
            // Intentionally leak the handle — we want the DLL to stay loaded.
        }
        Err(e) => {
            let win_err = unsafe { windows::Win32::Foundation::GetLastError() };
            log::error!(
                "Failed to pre-load onnxruntime.dll: {} (Win32 error {})",
                e, win_err.0
            );
        }
    }
}

/// Log diagnostic info about the ORT DLL environment (file existence, PATH).
fn diagnose_dll_load(dll_path: &std::path::Path) {
    let dll_str = dll_path.to_string_lossy();

    // Check the file exists and its size
    match std::fs::metadata(dll_path) {
        Ok(meta) => log::info!("DLL diagnostic: {} size={} bytes", dll_str, meta.len()),
        Err(e) => {
            log::error!("DLL diagnostic: cannot stat {}: {e}", dll_str);
            return;
        }
    }

    // Log PATH for debugging
    if let Ok(path_var) = std::env::var("PATH") {
        let dirs: Vec<&str> = path_var.split(';').take(20).collect();
        log::info!("DLL diagnostic: PATH (first 20 dirs): {:?}", dirs);
    }

    // Check companion DLLs exist (don't load them — just file checks)
    if let Some(parent) = dll_path.parent() {
        for dep in ["onnxruntime_providers_shared.dll"] {
            let dep_path = parent.join(dep);
            if dep_path.exists() {
                log::info!("DLL diagnostic: {} found", dep);
            } else {
                log::info!("DLL diagnostic: {} not present", dep);
            }
        }
    }
}

fn init_ort_with_dir(dll_dir: Option<&Path>) -> Result<(), BoxErr> {
    ORT_INIT.call_once(|| {
        // Prefer loading from our own DLL directory to avoid picking up
        // a wrong version (e.g. Python's onnxruntime).
        // Search order: explicit dir, exe dir, then fallback to system.
        let dll_name = "onnxruntime.dll";
        let candidates: Vec<std::path::PathBuf> = [
            dll_dir.map(|d| d.join(dll_name)),
            std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(dll_name))),
        ]
        .into_iter()
        .flatten()
        .filter(|p| p.exists())
        .collect();

        let lib_path = candidates.into_iter().next()
            .unwrap_or_else(|| std::path::PathBuf::from("onnxruntime"));
        log::info!("Loading ORT from: {}", lib_path.display());

        // Log diagnostic info (file existence, PATH, etc.)
        diagnose_dll_load(&lib_path);

        // Pre-load onnxruntime.dll with LOAD_WITH_ALTERED_SEARCH_PATH so its
        // dependencies are resolved from ITS directory, not from wherever the
        // host process has on PATH (e.g. PyQt5/Qt5/bin ships older vcruntime).
        preload_ort_dll(&lib_path);

        // Wrap ort::init_from in catch_unwind because the ort crate internally
        // panics (via expect()) when LoadLibraryExW fails for onnxruntime.dll.
        // Without this, the panic would poison the ORT_INIT Once and cause
        // cascading panics in all subsequent calls, ultimately crashing the
        // host application (e.g. via "panic in a function that cannot unwind"
        // in extern "system" COM callbacks).
        let init_result = std::panic::catch_unwind(|| {
            ort::init_from(lib_path.to_string_lossy().as_ref())
        });

        match init_result {
            Ok(Ok(builder)) => {
                let _ = builder.with_name("phonikud").commit();
                let available = query_ort_available_providers();
                log::info!("ORT available providers: {:?}", available);
            }
            Ok(Err(e)) => unsafe {
                let msg = format!("ORT init failed: {}", e);
                log::error!("{msg}");
                ORT_INIT_ERROR = Some(msg);
            },
            Err(panic_payload) => unsafe {
                let msg = if let Some(s) = panic_payload.downcast_ref::<String>() {
                    format!("ORT init panicked: {s}")
                } else if let Some(s) = panic_payload.downcast_ref::<&str>() {
                    format!("ORT init panicked: {s}")
                } else {
                    "ORT init panicked (unknown payload)".to_string()
                };
                log::error!("{msg}");
                ORT_INIT_ERROR = Some(msg);
            },
        }
    });
    unsafe {
        if let Some(ref err) = ORT_INIT_ERROR {
            return Err(err.clone().into());
        }
    }
    Ok(())
}

/// Query the ORT runtime for which execution providers are actually available
/// in the loaded onnxruntime.dll. This calls the C API directly.
fn query_ort_available_providers() -> Vec<String> {
    // Wrap in catch_unwind because ort::api() panics if ORT failed to load.
    let result = std::panic::catch_unwind(|| {
        query_ort_available_providers_inner()
    });
    match result {
        Ok(providers) => providers,
        Err(_) => {
            log::error!("query_ort_available_providers panicked");
            vec![]
        }
    }
}

fn query_ort_available_providers_inner() -> Vec<String> {
    unsafe {
        let api = ort::api();
        let mut providers: *mut *mut std::ffi::c_char = std::ptr::null_mut();
        let mut num_providers: i32 = 0;
        let status = (api.GetAvailableProviders)(&mut providers, &mut num_providers);
        if !status.0.is_null() {
            (api.ReleaseStatus)(status.0);
            return vec![];
        }
        let mut result = Vec::new();
        for i in 0..num_providers {
            let cstr = std::ffi::CStr::from_ptr(*providers.offset(i as isize));
            if let Ok(s) = cstr.to_str() {
                result.push(s.to_string());
            }
        }
        let _ = (api.ReleaseAvailableProviders)(providers, num_providers);
        result
    }
}

fn make_session_builder(threads: usize) -> Result<ort::session::builder::SessionBuilder, ort::Error> {
    let mut b = Session::builder()?;
    b = b.with_optimization_level(GraphOptimizationLevel::Level3)?;
    b = b.with_intra_threads(threads)?;
    if std::env::var("ORT_VERBOSE").is_ok() {
        b = b.with_log_level(ort::logging::LogLevel::Verbose)?;
    }
    Ok(b)
}

fn load_session(path: &Path, threads: usize) -> Result<Session, BoxErr> {
    let fname = path.file_name().unwrap_or_default().to_string_lossy().to_string();
    let session = make_session_builder(threads)?.commit_from_file(path)?;
    log::info!("Loaded {fname} with CPU");
    Ok(session)
}

// ---------------------------------------------------------------------------
// Fade helpers
// ---------------------------------------------------------------------------

/// Apply symmetric linear fade in and fade out.
fn apply_fade(audio: &mut [f32], fade_duration: f32, sample_rate: u32) {
    apply_fade_in(audio, fade_duration, sample_rate);
    apply_fade_out(audio, fade_duration, sample_rate);
}

fn apply_fade_in(audio: &mut [f32], fade_duration: f32, sample_rate: u32) {
    let fade_samples = (fade_duration * sample_rate as f32) as usize;
    let fade_len = fade_samples.min(audio.len());
    for i in 0..fade_len {
        audio[i] *= i as f32 / fade_len as f32;
    }
}

fn apply_fade_out(audio: &mut [f32], fade_duration: f32, sample_rate: u32) {
    let fade_samples = (fade_duration * sample_rate as f32) as usize;
    let len = audio.len();
    let fade_len = fade_samples.min(len);
    for i in 0..fade_len {
        audio[len - 1 - i] *= i as f32 / fade_len as f32;
    }
}

// ---------------------------------------------------------------------------
// Piper VITS config (loaded from model.config.json)
// ---------------------------------------------------------------------------

#[derive(Debug, serde::Deserialize)]
struct PiperConfig {
    audio: PiperAudioConfig,
    phoneme_id_map: HashMap<String, Vec<i64>>,
    inference: PiperInferenceConfig,
}

#[derive(Debug, serde::Deserialize)]
struct PiperAudioConfig {
    sample_rate: u32,
}

#[derive(Debug, serde::Deserialize)]
struct PiperInferenceConfig {
    noise_scale: f32,
    length_scale: f32,
    noise_w: f32,
}

// ---------------------------------------------------------------------------
// PiperTTS
// ---------------------------------------------------------------------------

/// Piper VITS TTS engine.
pub struct PiperTTS {
    session: Session,
    config: PiperConfig,
    fade_duration: f32,
}

impl PiperTTS {
    /// Create a new TTS engine from the given configuration.
    ///
    /// Loads `model.onnx` and `model.config.json` from `config.onnx_dir`.
    pub fn new(config: &TTSConfig) -> Result<Self, BoxErr> {
        // Derive the DLL directory (parent of models dir)
        let dll_dir = config.onnx_dir.parent();
        init_ort_with_dir(dll_dir)?;

        let model_path = config.onnx_dir.join("model.onnx");
        let config_path = config.onnx_dir.join("model.config.json");

        log::info!("Loading Piper config from: {}", config_path.display());
        let config_text = std::fs::read_to_string(&config_path)
            .map_err(|e| format!("Failed to read {}: {e}", config_path.display()))?;
        let piper_config: PiperConfig = serde_json::from_str(&config_text)
            .map_err(|e| format!("Failed to parse {}: {e}", config_path.display()))?;
        log::info!(
            "Piper config: sample_rate={}, noise_scale={}, length_scale={}, noise_w={}, phoneme_map_size={}",
            piper_config.audio.sample_rate,
            piper_config.inference.noise_scale,
            piper_config.inference.length_scale,
            piper_config.inference.noise_w,
            piper_config.phoneme_id_map.len(),
        );

        log::info!("Loading Piper ONNX model from: {}", model_path.display());
        let t0 = std::time::Instant::now();
        let session = load_session(&model_path, config.threads)?;
        log::info!("Piper model loaded in {:?}", t0.elapsed());

        Ok(Self {
            session,
            config: piper_config,
            fade_duration: config.fade_duration,
        })
    }

    /// Get the audio sample rate.
    pub fn sample_rate(&self) -> u32 {
        self.config.audio.sample_rate
    }

    /// Run inference: IPA string -> f32 PCM audio.
    ///
    /// `_style_json` and `_steps` are kept for API compatibility but ignored
    /// (Piper VITS does not use style or diffusion steps).
    pub fn infer(
        &mut self,
        ipa: &str,
        _style_json: Option<&str>,
        _steps: Option<u32>,
    ) -> Result<Vec<f32>, BoxErr> {
        let phoneme_ids = self.phoneme_to_ids(ipa);
        let seq_len = phoneme_ids.len();

        if seq_len == 0 {
            log::warn!("Empty phoneme sequence for IPA: \"{}\"", ipa);
            return Ok(Vec::new());
        }

        // Build input tensors
        let input_ids = Array2::from_shape_vec((1, seq_len), phoneme_ids)?;
        let input_lengths = Array1::from_vec(vec![seq_len as i64]);
        let scales = Array1::from_vec(vec![
            self.config.inference.noise_scale,
            self.config.inference.length_scale,
            self.config.inference.noise_w,
        ]);

        let input_value = Value::from_array(input_ids)?;
        let lengths_value = Value::from_array(input_lengths)?;
        let scales_value = Value::from_array(scales)?;

        let t0 = std::time::Instant::now();
        let outputs = self.session.run(ort::inputs![
            "input" => input_value,
            "input_lengths" => lengths_value,
            "scales" => scales_value,
        ])?;
        log::info!("Piper inference: {:?} (seq_len={})", t0.elapsed(), seq_len);

        let (_shape, data) = outputs["output"].try_extract_tensor::<f32>()?;
        let mut samples: Vec<f32> = data.iter().copied().collect();

        // Volume boost (matches reference Python code): multiply by 2, clamp to [-1, 1]
        for s in &mut samples {
            *s = (*s * 2.0).clamp(-1.0, 1.0);
        }

        Ok(samples)
    }

    /// Stream inference: runs a single-pass Piper inference and sends all
    /// samples to the sink callback.
    ///
    /// Applies fade-in if `is_first`, fade-out if `is_last`.
    pub fn infer_stream(
        &mut self,
        ipa: &str,
        style_json: Option<&str>,
        steps: Option<u32>,
        is_first: bool,
        is_last: bool,
        mut sink: impl FnMut(Vec<f32>) -> Result<(), BoxErr>,
    ) -> Result<(), BoxErr> {
        let mut audio = self.infer(ipa, style_json, steps)?;

        if audio.is_empty() {
            return Ok(());
        }

        let sr = self.sample_rate();
        if is_first {
            apply_fade_in(&mut audio, self.fade_duration, sr);
        }
        if is_last {
            apply_fade_out(&mut audio, self.fade_duration, sr);
        }

        sink(audio)
    }

    /// Convert an IPA string to a sequence of phoneme token IDs using the
    /// model's `phoneme_id_map`.
    ///
    /// Format: BOS("^") + for each char: IDs + PAD("_") + EOS("$")
    fn phoneme_to_ids(&self, ipa: &str) -> Vec<i64> {
        let map = &self.config.phoneme_id_map;
        let mut ids = Vec::new();

        // BOS token
        if let Some(bos_ids) = map.get("^") {
            ids.extend_from_slice(bos_ids);
        }

        // Pad token looked up once
        let pad_ids = map.get("_");

        for ch in ipa.chars() {
            let key = ch.to_string();
            if let Some(char_ids) = map.get(&key) {
                ids.extend_from_slice(char_ids);
                // Append pad after each phoneme
                if let Some(pad) = pad_ids {
                    ids.extend_from_slice(pad);
                }
            } else {
                log::warn!("Phoneme '{}' (U+{:04X}) not in phoneme_id_map, skipping", ch, ch as u32);
            }
        }

        // EOS token
        if let Some(eos_ids) = map.get("$") {
            ids.extend_from_slice(eos_ids);
        }

        ids
    }
}
