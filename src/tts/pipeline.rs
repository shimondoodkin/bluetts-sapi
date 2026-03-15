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

/// Find CUDA toolkit bin directory and add it to PATH.
/// The CUDA toolkit installs to `C:\Program Files\NVIDIA GPU Computing Toolkit\CUDA\v12.x\bin\`
/// but this may not be on PATH, causing ORT CUDA EP to silently fail.
fn add_cuda_to_dll_search_path() {
    // Check if cudart64_12.dll is already on PATH
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in path_var.split(';') {
            if std::path::Path::new(dir).join("cudart64_12.dll").exists() {
                log::info!("CUDA runtime already on PATH: {}", dir);
                return;
            }
        }
    }

    let cuda_base = std::path::Path::new(r"C:\Program Files\NVIDIA GPU Computing Toolkit\CUDA");
    if !cuda_base.exists() {
        return;
    }

    // Find the newest CUDA 12.x version directory
    let mut best_dir: Option<std::path::PathBuf> = None;
    if let Ok(versions) = std::fs::read_dir(cuda_base) {
        for ver in versions.flatten() {
            let name = ver.file_name();
            let name_str = name.to_string_lossy();
            if name_str.starts_with("v12.") {
                let bin_dir = ver.path().join("bin");
                if bin_dir.join("cudart64_12.dll").exists() {
                    best_dir = Some(bin_dir);
                }
            }
        }
    }

    if let Some(dir) = best_dir {
        log::info!("Adding CUDA toolkit bin to PATH: {}", dir.display());
        if let Ok(current_path) = std::env::var("PATH") {
            std::env::set_var("PATH", format!("{};{}", dir.display(), current_path));
        }
    }
}

/// Find cuDNN 9 DLL directory and add it to PATH.
/// This is needed because the NVIDIA cuDNN exe installer puts DLLs in
/// `C:\Program Files\NVIDIA\CUDNN\v9.x\bin\12.x\` which is not on PATH.
fn add_cudnn_to_dll_search_path() {
    let cudnn_base = std::path::Path::new(r"C:\Program Files\NVIDIA\CUDNN");
    if !cudnn_base.exists() {
        return;
    }

    // Find the newest cuDNN version dir containing cudnn64_9.dll
    let mut best_dir: Option<std::path::PathBuf> = None;
    if let Ok(versions) = std::fs::read_dir(cudnn_base) {
        for ver in versions.flatten() {
            if let Some(dir) = find_cudnn_dll_dir(&ver.path()) {
                best_dir = Some(dir);
            }
        }
    }

    if let Some(dir) = best_dir {
        log::info!("Adding cuDNN DLL path to PATH: {}", dir.display());
        // Prepend to PATH so dependent DLLs can be found
        if let Ok(current_path) = std::env::var("PATH") {
            std::env::set_var("PATH", format!("{};{}", dir.display(), current_path));
        }
    }
}

/// Recursively find a directory containing cudnn64_9.dll under the given path.
fn find_cudnn_dll_dir(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && path.file_name().and_then(|f| f.to_str()) == Some("cudnn64_9.dll") {
                return Some(dir.to_path_buf());
            }
            if path.is_dir() {
                if let Some(found) = find_cudnn_dll_dir(&path) {
                    return Some(found);
                }
            }
        }
    }
    None
}

/// Find OpenVINO runtime DLLs and add to PATH.
/// Checks common install locations and the exe's own directory.
fn add_openvino_to_dll_search_path() {
    // Check if openvino.dll is already findable
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in path_var.split(';') {
            if std::path::Path::new(dir).join("openvino.dll").exists() {
                log::info!("OpenVINO already on PATH: {}", dir);
                return;
            }
        }
    }

    // Check exe directory (for deployed installs)
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("openvino.dll").exists() {
                log::info!("OpenVINO found next to exe: {}", dir.display());
                if let Ok(current_path) = std::env::var("PATH") {
                    std::env::set_var("PATH", format!("{};{}", dir.display(), current_path));
                }
                return;
            }
        }
    }

    // Check common OpenVINO install locations
    let search_bases = [
        std::path::PathBuf::from(r"C:\Program Files (x86)\Intel\openvino"),
        std::path::PathBuf::from(r"C:\Program Files\Intel\openvino"),
        std::path::PathBuf::from(r"C:\Intel\openvino"),
    ];
    for base in &search_bases {
        // Try exact path and versioned paths (openvino_2025.3.0, etc.)
        let candidates: Vec<std::path::PathBuf> = std::iter::once(base.clone())
            .chain(
                base.parent()
                    .and_then(|p| std::fs::read_dir(p).ok())
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.file_name().and_then(|f| f.to_str()).map_or(false, |n| n.starts_with("openvino")))
            )
            .collect();

        for candidate in candidates {
            let bin_dir = candidate.join("runtime").join("bin").join("intel64").join("Release");
            if bin_dir.join("openvino.dll").exists() {
                log::info!("Adding OpenVINO DLL path to PATH: {}", bin_dir.display());
                if let Ok(current_path) = std::env::var("PATH") {
                    std::env::set_var("PATH", format!("{};{}", bin_dir.display(), current_path));
                }
                return;
            }
        }
    }
}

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
        for dep in ["onnxruntime_providers_shared.dll", "DirectML.dll"] {
            let dep_path = parent.join(dep);
            if dep_path.exists() {
                log::info!("DLL diagnostic: {} found", dep);
            } else {
                log::info!("DLL diagnostic: {} not present", dep);
            }
        }
    }
}

fn init_ort() -> Result<(), BoxErr> {
    init_ort_with_dir(None)
}

fn init_ort_with_dir(dll_dir: Option<&Path>) -> Result<(), BoxErr> {
    ORT_INIT.call_once(|| {
        // Add CUDA toolkit and cuDNN DLL directories to PATH so ORT CUDA EP can find them.
        add_cuda_to_dll_search_path();
        add_cudnn_to_dll_search_path();
        // Add OpenVINO runtime DLLs to search path.
        add_openvino_to_dll_search_path();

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

/// Detect available providers by checking for EP DLLs next to the exe.
fn detect_available_providers() -> Vec<&'static str> {
    let mut providers = Vec::new();
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));

    let check_dll = |name: &str| -> bool {
        // Check exe dir and PATH
        if let Some(ref dir) = exe_dir {
            if dir.join(name).exists() {
                return true;
            }
        }
        if let Ok(path_var) = std::env::var("PATH") {
            for dir in path_var.split(';') {
                if std::path::Path::new(dir).join(name).exists() {
                    return true;
                }
            }
        }
        false
    };

    if check_dll("onnxruntime_providers_tensorrt.dll") {
        providers.push("TensorRT");
    }
    if check_dll("onnxruntime_providers_cuda.dll") {
        providers.push("CUDA");
    }
    if check_dll("onnxruntime_providers_openvino.dll") {
        providers.push("OpenVINO");
    }
    // DirectML is built into the WinML onnxruntime.dll, no separate DLL needed
    // but it's unreliable on low-end GPUs, so only add if explicitly requested
    if std::env::var("PHONIKUD_USE_DIRECTML").is_ok() {
        providers.push("DirectML");
    }

    providers
}

fn make_session_builder(threads: usize) -> Result<ort::session::builder::SessionBuilder, ort::Error> {
    let mut b = Session::builder()?;
    b = b.with_optimization_level(GraphOptimizationLevel::Level3)?;
    b = b.with_intra_threads(threads)?;
    if std::env::var("ORT_VERBOSE").is_ok() {
        b = b.with_log_level(ort::logging::LogLevel::Verbose)?;
    }
    // Disable ORT's heuristic that moves small ops to CPU.
    // Set ORT_NO_CPU_FALLBACK=1 to force all nodes onto the accelerator EP.
    if std::env::var("ORT_NO_CPU_FALLBACK").is_ok() {
        unsafe {
            let api = ort::api();
            let key = std::ffi::CString::new("session.disable_cpu_ep_fallback").unwrap();
            let val = std::ffi::CString::new("1").unwrap();
            let status = (api.AddSessionConfigEntry)(
                ort::AsPointer::ptr(&b) as *mut _,
                key.as_ptr(),
                val.as_ptr(),
            );
            if !status.0.is_null() {
                log::warn!("Failed to set disable_cpu_ep_fallback");
                (api.ReleaseStatus)(status.0);
            }
        }
    }
    Ok(b)
}

fn load_session_with_device(path: &Path, threads: usize, device: &str) -> Result<Session, BoxErr> {
    let fname = path.file_name().unwrap_or_default().to_string_lossy().to_string();

    let force_cpu = device == "cpu" || std::env::var("PHONIKUD_FORCE_CPU").is_ok();

    if !force_cpu {
        let available = detect_available_providers();
        log::info!("Available EPs for {fname}: {:?}", available);

        for ep_name in &available {
            let result = match *ep_name {
                "TensorRT" => {
                    let cache_dir = path.parent().unwrap_or(path).to_string_lossy().to_string();
                    make_session_builder(threads)
                        .and_then(|b| b.with_execution_providers([
                            ort::execution_providers::TensorRTExecutionProvider::default()
                                .with_fp16(true)
                                .with_engine_cache(true)
                                .with_engine_cache_path(&cache_dir)
                                .build()
                        ]))
                        .and_then(|b| b.commit_from_file(path))
                }
                "CUDA" => make_session_builder(threads)
                    .and_then(|b| b.with_execution_providers([ort::execution_providers::CUDAExecutionProvider::default().build()]))
                    .and_then(|b| b.commit_from_file(path)),
                "OpenVINO" => make_session_builder(threads)
                    .and_then(|b| b.with_execution_providers([ort::execution_providers::OpenVINO::default().build()]))
                    .and_then(|b| b.commit_from_file(path)),
                "DirectML" => make_session_builder(threads)
                    .and_then(|b| b.with_execution_providers([ort::execution_providers::DirectMLExecutionProvider::default().build()]))
                    .and_then(|b| b.commit_from_file(path)),
                _ => continue,
            };

            match result {
                Ok(session) => {
                    log::info!("Loaded {fname} with {ep_name}");
                    return Ok(session);
                }
                Err(e) => {
                    log::info!("{ep_name} failed for {fname}: {e}");
                }
            }
        }
    }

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
        let session = load_session_with_device(&model_path, config.threads, &config.device)?;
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
