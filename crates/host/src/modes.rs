//! The ways the models can run, and which of them this computer can.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};

/// The step model every mode but the default needs.
const FULL_MODEL: &str = "vector_estimator.onnx";
const CUDNN_DLL: &str = "cudnn64_9.dll";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The default: the small step model on the CPU.
    CpuInt8,
    CpuFull,
    /// A graphics card through DirectML, by its DXGI index.
    DirectMl(u32),
    Cuda,
    /// Intel graphics through OpenVINO.
    OpenVino,
    /// The model author's own engine for the step model.
    GpuEngine,
}

impl Mode {
    /// As settings files have it.
    pub fn id(&self) -> String {
        match self {
            Mode::CpuInt8 => "cpu-int8".into(),
            Mode::CpuFull => "cpu-full".into(),
            Mode::DirectMl(card) => format!("directml:{card}"),
            Mode::Cuda => "cuda".into(),
            Mode::OpenVino => "openvino".into(),
            Mode::GpuEngine => "gpu-engine".into(),
        }
    }

    pub fn parse(id: &str) -> Option<Mode> {
        Some(match id {
            "cpu-int8" => Mode::CpuInt8,
            "cpu-full" => Mode::CpuFull,
            "cuda" => Mode::Cuda,
            "openvino" => Mode::OpenVino,
            "gpu-engine" => Mode::GpuEngine,
            _ => Mode::DirectMl(id.strip_prefix("directml:")?.parse().ok()?),
        })
    }
}

/// What decides which modes this computer can run.
pub struct Machine {
    pub models: PathBuf,
    /// The folder the helper is in, where extra runtimes go.
    pub helper: PathBuf,
    /// Graphics cards with their DXGI index.
    pub adapters: Vec<(u32, String)>,
    /// The folder of NVIDIA's cuDNN 9, which the CUDA runtime needs.
    pub cudnn: Option<PathBuf>,
}

impl Machine {
    pub fn detect(models: &Path, helper: &Path) -> Self {
        Self { models: models.into(), helper: helper.into(), adapters: adapters(), cudnn: cudnn() }
    }

    /// Where the CUDA build of ONNX Runtime goes.
    pub fn cuda_dll(&self) -> PathBuf {
        self.helper.join(r"runtimes\cuda\onnxruntime.dll")
    }

    /// Where the OpenVINO build of ONNX Runtime goes, with OpenVINO itself.
    pub fn openvino_dll(&self) -> PathBuf {
        self.helper.join(r"runtimes\openvino\onnxruntime.dll")
    }
}

/// The cuDNN folder: NVIDIA's own place, or one already on the search path. An
/// elevated process takes only the former: the path can be set by any program.
pub fn cudnn() -> Option<PathBuf> {
    let elevated = bluetts_protocol::is_elevated();
    let path = std::env::var_os("PATH").filter(|_| !elevated).unwrap_or_default();
    std::env::split_paths(&path).find(|dir| dir.join(CUDNN_DLL).is_file()).or_else(|| {
        let program_files = windows_registry::LOCAL_MACHINE
            .open(r"SOFTWARE\Microsoft\Windows\CurrentVersion")
            .and_then(|key| key.get_string("ProgramFilesDir"))
            .ok()?;
        cudnn_under(&Path::new(&program_files).join(r"NVIDIA\CUDNN"))
    })
}

/// Where a worker with its own runtime looks for DLLs: `first`, then this process's search
/// path, or only the machine's own when elevated.
pub fn search_path(elevated: bool, own: &OsStr, machine: &OsStr, first: Option<&Path>) -> Vec<PathBuf> {
    let rest = if elevated { machine } else { own };
    first.map(Path::to_path_buf).into_iter().chain(std::env::split_paths(rest)).collect()
}

/// The search path every user of the computer gets, which takes an
/// administrator to change.
pub fn machine_path() -> OsString {
    windows_registry::LOCAL_MACHINE
        .open(r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment")
        .and_then(|key| key.get_string("Path"))
        .unwrap_or_default()
        .into()
}

/// The newest `v*\bin\12.*[\x64]` under `root` that has cuDNN 9 for CUDA 12.
pub fn cudnn_under(root: &Path) -> Option<PathBuf> {
    let folders = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
    let name = |dir: &Path| dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let version = |text: &str| -> Vec<u32> {
        text.trim_start_matches('v').split('.').filter_map(|part| part.parse().ok()).collect()
    };
    let mut found = Vec::new();
    for release in folders(root) {
        for cuda in folders(&release.join("bin")).filter(|dir| name(dir).starts_with("12.")) {
            let order = (version(&name(&release)), version(&name(&cuda)));
            found.extend([cuda.join("x64"), cuda].into_iter().find(|d| d.join(CUDNN_DLL).is_file()).map(|d| (order, d)));
        }
    }
    found.into_iter().max().map(|(_, dir)| dir)
}

/// The real graphics cards, or none if Windows will not say.
fn adapters() -> Vec<(u32, String)> {
    // SAFETY: plain DXGI enumeration; every call's result is checked.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return Vec::new() };
        (0..)
            .map_while(|i| factory.EnumAdapters1(i).ok().map(|adapter| (i, adapter)))
            .filter_map(|(i, adapter)| {
                let desc = adapter.GetDesc1().ok()?;
                if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                    return None;
                }
                let end = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
                Some((i, String::from_utf16_lossy(&desc.Description[..end])))
            })
            .collect()
    }
}

/// One line of the "How voices run" list.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Choice {
    pub id: String,
    pub label: String,
    /// Why this computer cannot run it.
    pub unavailable: Option<String>,
}

fn choice(mode: Mode, label: impl Into<String>, unavailable: Option<String>) -> Choice {
    Choice { id: mode.id(), label: label.into(), unavailable }
}

pub fn list(machine: &Machine) -> Vec<Choice> {
    let full = (!machine.models.join(FULL_MODEL).is_file())
        .then(|| "needs the full-size model, which is not installed".to_owned());
    let no_card = || "no graphics card was found".to_owned();
    let mut list = vec![
        choice(Mode::CpuInt8, "CPU, small model (default)", None),
        choice(Mode::CpuFull, "CPU, full-size model", full.clone()),
    ];
    for (i, name) in &machine.adapters {
        list.push(choice(Mode::DirectMl(*i), format!("{name} (DirectX)"), full.clone()));
    }
    let cuda = full.clone().or_else(|| {
        if !machine.adapters.iter().any(|(_, name)| name.contains("NVIDIA")) {
            Some("needs an NVIDIA graphics card".to_owned())
        } else if !machine.cuda_dll().is_file() {
            Some(r"the runtime is not installed (runtimes\cuda)".to_owned())
        } else {
            machine.cudnn.is_none().then(|| "needs NVIDIA's cuDNN 9, which is not installed".to_owned())
        }
    });
    list.push(choice(Mode::Cuda, "NVIDIA CUDA", cuda));
    let openvino = full.clone().or_else(|| {
        if !machine.adapters.iter().any(|(_, name)| name.contains("Intel")) {
            Some("needs Intel graphics".to_owned())
        } else {
            (!machine.openvino_dll().is_file()).then(|| r"the runtime is not installed (runtimes\openvino)".to_owned())
        }
    });
    let engine = full.or_else(|| machine.adapters.is_empty().then(no_card));
    list.push(choice(Mode::GpuEngine, "Graphics card, the model author's engine", engine));
    list.push(choice(Mode::OpenVino, "Intel graphics (OpenVINO)", openvino));
    list
}
