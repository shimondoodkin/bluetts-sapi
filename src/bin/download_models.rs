//! Phonikud TTS model downloader with progress bars.
//!
//! Downloads ONNX models, phonikud model, tokenizer, style configs,
//! and ONNX Runtime from HuggingFace / GitHub.

use indicatif::{MultiProgress, ProgressBar, ProgressStyle};
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process;

const ORT_VERSION: &str = "1.23.0-dev-20250730-1206-a89b038cd2";
const ORT_PACKAGE: &str = "microsoft.ai.machinelearning";


struct DownloadFile {
    url: &'static str,
    /// Path relative to install dir
    rel_path: &'static str,
}

const FILES: &[DownloadFile] = &[
    // Piper VITS TTS model + config
    DownloadFile { url: "https://huggingface.co/thewh1teagle/phonikud-tts-checkpoints/resolve/main/shaul.onnx", rel_path: "models/model.onnx" },
    DownloadFile { url: "https://huggingface.co/thewh1teagle/phonikud-tts-checkpoints/resolve/main/model.config.json", rel_path: "models/model.config.json" },
    // Phonikud G2P (diacritization)
    DownloadFile { url: "https://huggingface.co/thewh1teagle/phonikud-onnx/resolve/main/phonikud-1.0.int8.onnx", rel_path: "models/phonikud.onnx" },
    DownloadFile { url: "https://huggingface.co/dicta-il/dictabert-large-char-menaked/raw/main/tokenizer.json", rel_path: "models/tokenizer.json" },
];

fn default_install_dir() -> PathBuf {
    // Try to find install dir: same directory as this executable, or Program Files
    let exe_dir = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()));

    if let Some(dir) = &exe_dir {
        // If we're in the install directory (has phonikud_sapi.dll), use it
        if dir.join("phonikud_sapi.dll").exists() {
            return dir.clone();
        }
    }

    PathBuf::from(r"C:\Program Files\Phonikud TTS")
}

fn download_file(client: &reqwest::blocking::Client, url: &str, dest: &Path, pb: &ProgressBar) -> Result<(), String> {
    let resp = client
        .get(url)
        .send()
        .map_err(|e| format!("request failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }

    let total = resp.content_length().unwrap_or(0);
    if total > 0 {
        pb.set_length(total);
    }

    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
    }

    let mut file = fs::File::create(dest).map_err(|e| format!("create file failed: {e}"))?;
    let bytes = resp.bytes().map_err(|e| format!("read failed: {e}"))?;
    file.write_all(&bytes).map_err(|e| format!("write failed: {e}"))?;
    pb.set_position(bytes.len() as u64);

    Ok(())
}

fn download_ort(client: &reqwest::blocking::Client, install_dir: &Path, pb: &ProgressBar) -> Result<(), String> {
    let ort_dll = install_dir.join("onnxruntime.dll");
    if ort_dll.exists() {
        pb.finish_with_message("onnxruntime.dll (exists, skipped)");
        return Ok(());
    }

    // WinML nightly build from Azure DevOps ORT-Nightly feed
    let url = format!(
        "https://aiinfra.pkgs.visualstudio.com/PublicPackages/_packaging/ORT-Nightly/nuget/v3/flat2/{pkg}/{ver}/{pkg}.{ver}.nupkg",
        pkg = ORT_PACKAGE,
        ver = ORT_VERSION,
    );
    pb.set_message(format!("onnxruntime WinML v{ORT_VERSION} (downloading...)"));

    let resp = client
        .get(&url)
        .send()
        .map_err(|e| format!("request failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }

    let total = resp.content_length().unwrap_or(0);
    if total > 0 {
        pb.set_length(total);
    }

    let bytes = resp.bytes().map_err(|e| format!("read failed: {e}"))?;
    pb.set_position(bytes.len() as u64);

    // Extract onnxruntime.dll from WinML nupkg (runtimes/win-x64/_native/)
    let cursor = std::io::Cursor::new(&bytes);
    let mut archive = zip::ZipArchive::new(cursor).map_err(|e| format!("zip open failed: {e}"))?;

    let mut found_ort = false;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| format!("zip entry failed: {e}"))?;
        let name = entry.name().to_string();
        if name.ends_with("onnxruntime.dll") {
            let mut out = fs::File::create(&ort_dll).map_err(|e| format!("create failed: {e}"))?;
            std::io::copy(&mut entry, &mut out).map_err(|e| format!("extract failed: {e}"))?;
            found_ort = true;
        }
    }

    if found_ort {
        pb.finish_with_message("onnxruntime.dll (WinML, OK)");
        Ok(())
    } else {
        Err("onnxruntime.dll not found in nupkg".to_string())
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();

    let mut install_dir = default_install_dir();
    let mut force = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--dir" | "-d" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("Error: --dir requires a path argument");
                    process::exit(1);
                }
                install_dir = PathBuf::from(&args[i]);
            }
            "--force" | "-f" => {
                force = true;
            }
            "--help" | "-h" => {
                println!("Phonikud TTS Model Downloader");
                println!();
                println!("Usage: phonikud-download [OPTIONS]");
                println!();
                println!("Options:");
                println!("  -d, --dir <PATH>   Install directory (default: auto-detect or Program Files)");
                println!("  -f, --force        Re-download all files even if they exist");
                println!("  -h, --help         Show this help");
                process::exit(0);
            }
            other => {
                eprintln!("Unknown option: {other}");
                process::exit(1);
            }
        }
        i += 1;
    }

    println!("Phonikud TTS Model Downloader");
    println!("Install directory: {}", install_dir.display());
    println!();

    // Create directories
    fs::create_dir_all(install_dir.join("models")).ok();
    fs::create_dir_all(install_dir.join("models/voices")).ok();
    fs::create_dir_all(install_dir.join("dictionaries")).ok();

    let client = reqwest::blocking::Client::builder()
        .user_agent("Phonikud-TTS-Downloader/1.0")
        .build()
        .expect("failed to create HTTP client");

    let multi = MultiProgress::new();
    let style = ProgressStyle::default_bar()
        .template("{msg:40} [{bar:30.cyan/dim}] {bytes}/{total_bytes}")
        .expect("invalid template")
        .progress_chars("=> ");

    let done_style = ProgressStyle::default_bar()
        .template("{msg}")
        .expect("invalid template");

    let mut errors = Vec::new();

    // Download ONNX Runtime
    {
        let pb = multi.add(ProgressBar::new(0));
        pb.set_style(style.clone());
        pb.set_message("onnxruntime.dll");
        match download_ort(&client, &install_dir, &pb) {
            Ok(()) => pb.set_style(done_style.clone()),
            Err(e) => {
                pb.finish_with_message(format!("onnxruntime.dll FAILED: {e}"));
                pb.set_style(done_style.clone());
                errors.push(format!("onnxruntime.dll: {e}"));
            }
        }
    }

    // Download model files
    for file in FILES {
        let dest = install_dir.join(file.rel_path);
        let name = Path::new(file.rel_path)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string();

        let pb = multi.add(ProgressBar::new(0));
        pb.set_style(style.clone());
        pb.set_message(name.clone());

        if !force && dest.exists() {
            pb.finish_with_message(format!("{name} (exists, skipped)"));
            pb.set_style(done_style.clone());
            continue;
        }

        let url = file.url;
        println!("Downloading {name}");
        println!("  from: {url}");
        println!("  to:   {}", dest.display());

        match download_file(&client, url, &dest, &pb) {
            Ok(()) => {
                let size = fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
                let size_mb = size as f64 / 1_048_576.0;
                pb.finish_with_message(format!("{name} ({size_mb:.1} MB) OK"));
                pb.set_style(done_style.clone());
            }
            Err(e) => {
                pb.finish_with_message(format!("{name} FAILED: {e}"));
                pb.set_style(done_style.clone());
                errors.push(format!("{name}: {e}"));
            }
        }
    }

    println!();
    if errors.is_empty() {
        println!("All files downloaded successfully!");
    } else {
        println!("Download completed with {} error(s):", errors.len());
        for e in &errors {
            println!("  - {e}");
        }
        process::exit(1);
    }
}
