use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// NuGet package for CPU-only ORT.
const NUGET_ORT_PACKAGE: &str = "microsoft.ml.onnxruntime";

/// NuGet v3 flat-container base URL for version discovery.
const NUGET_FLAT_BASE: &str = "https://api.nuget.org/v3-flatcontainer";

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());

    let (ort_lib_dir, version) = download_or_reuse_ort(&manifest_dir);
    println!("cargo:warning=Using ORT v{}", version);

    copy_dlls_to_target(&ort_lib_dir);

    println!(
        "cargo:rustc-env=ORT_DYLIB_PATH={}",
        ort_lib_dir.join("onnxruntime.dll").display()
    );
    println!("cargo:warning=Using ORT variant: cpu ({})", ort_lib_dir.display());
    println!("cargo:rerun-if-changed=build.rs");
}

// ---------------------------------------------------------------------------
// ORT CPU download from NuGet
// ---------------------------------------------------------------------------

fn download_or_reuse_ort(manifest_dir: &Path) -> (PathBuf, String) {
    let version = nuget_latest_version(NUGET_ORT_PACKAGE);
    let folder = format!("ort-cpu-{}", version);
    let lib_dir = manifest_dir.join(&folder).join("lib");

    if !lib_dir.exists() {
        println!("cargo:warning=Downloading ORT v{} from NuGet...", version);
        let _ = fs::create_dir_all(&lib_dir);

        let nupkg_url = format!(
            "https://globalcdn.nuget.org/packages/{pkg}.{ver}.nupkg?packageVersion={ver}",
            pkg = NUGET_ORT_PACKAGE,
            ver = version,
        );
        let tmp_dir = manifest_dir.join(format!("_tmp_ort_cpu_{}", version));
        let tmp_zip = manifest_dir.join(format!("_tmp_ort_cpu_{}.zip", version));
        curl_download(&nupkg_url, &tmp_zip);
        extract_zip(&tmp_zip, &tmp_dir);
        let _ = fs::remove_file(&tmp_zip);

        let native_dir = tmp_dir
            .join("runtimes")
            .join("win-x64")
            .join("native");
        for dll in ["onnxruntime.dll", "onnxruntime_providers_shared.dll"] {
            let src = native_dir.join(dll);
            if src.exists() {
                fs::copy(&src, lib_dir.join(dll)).expect(&format!("Failed to copy {}", dll));
                println!("cargo:warning=Copied {} from NuGet ORT", dll);
            }
        }
        let lib_file = native_dir.join("onnxruntime.lib");
        if lib_file.exists() {
            let _ = fs::copy(&lib_file, lib_dir.join("onnxruntime.lib"));
        }
        let _ = fs::remove_dir_all(&tmp_dir);

        println!("cargo:warning=ORT CPU assembled in {}", lib_dir.display());
    }

    (lib_dir, version)
}

// ---------------------------------------------------------------------------
// Version discovery helpers
// ---------------------------------------------------------------------------

fn nuget_latest_version(package: &str) -> String {
    let index_url = format!("{}/{}/index.json", NUGET_FLAT_BASE, package);
    let json_str = curl_fetch_string(&index_url);
    extract_json_string_array_last(&json_str, "versions")
        .expect("No versions found in NuGet index")
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn curl_download(url: &str, dest: &Path) {
    let status = Command::new("curl")
        .args(["-L", "-o", dest.to_str().unwrap(), url])
        .status()
        .expect("Failed to run curl");
    assert!(status.success(), "curl download failed for {}", url);
}

fn curl_fetch_string(url: &str) -> String {
    let output = Command::new("curl")
        .args(["-s", "-L", url])
        .output()
        .expect("Failed to run curl");
    assert!(output.status.success(), "Failed to fetch {}", url);
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn extract_zip(zip_path: &Path, dest_dir: &Path) {
    let _ = fs::create_dir_all(dest_dir);
    let status = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!(
                "Expand-Archive -Path '{}' -DestinationPath '{}' -Force",
                zip_path.display(),
                dest_dir.display()
            ),
        ])
        .status()
        .expect("Failed to run PowerShell Expand-Archive");
    assert!(status.success(), "Expand-Archive failed");
}

fn extract_json_string_array_last(json: &str, key: &str) -> Option<String> {
    let search = format!("\"{}\"", key);
    let start = json.find(&search)?;
    let bracket_end = json[start..].find(']')? + start;
    let section = &json[start..=bracket_end];

    let mut last = None;
    let mut i = 0;
    let bytes = section.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'"' {
            i += 1;
            let s_start = i;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            let s = &section[s_start..i];
            if s != key && !s.is_empty() {
                last = Some(s.to_string());
            }
        }
        i += 1;
    }
    last
}

/// DLLs to ship (CPU build).
const SHIP_DLLS: &[&str] = &[
    "onnxruntime.dll",
];

fn copy_dlls_to_target(ort_lib_dir: &Path) {
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let target_dir = out_dir
        .ancestors()
        .nth(3)
        .expect("Could not determine target directory");

    for dll_name in SHIP_DLLS {
        let src = ort_lib_dir.join(dll_name);
        if src.exists() {
            let dst = target_dir.join(dll_name);
            match fs::copy(&src, &dst) {
                Ok(_) => println!("cargo:warning=Copied {} to {}", dll_name, dst.display()),
                Err(e) => println!("cargo:warning=Failed to copy {}: {}", dll_name, e),
            }
        }
    }
}
