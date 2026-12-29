use std::fs;
use std::path::PathBuf;

use bluetts_host::modes::{self, Machine, Mode};
use bluetts_host::settings::Settings;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bluetts-modes-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn machine(name: &str, full_model: bool, cuda: bool, cards: &[&str]) -> Machine {
    let dir = folder(name);
    if full_model {
        fs::write(dir.join("vector_estimator.onnx"), "x").unwrap();
    }
    if cuda {
        fs::create_dir_all(dir.join(r"runtimes\cuda")).unwrap();
        fs::write(dir.join(r"runtimes\cuda\onnxruntime.dll"), "x").unwrap();
    }
    let adapters = cards.iter().enumerate().map(|(i, c)| (i as u32, c.to_string())).collect();
    Machine { models: dir.clone(), helper: dir.clone(), adapters, cudnn: cuda.then_some(dir) }
}

fn reason(machine: &Machine, id: &str) -> Option<String> {
    modes::list(machine).into_iter().find(|c| c.id == id).unwrap().unavailable
}

#[test]
fn every_id_reads_back() {
    for mode in [Mode::CpuInt8, Mode::CpuFull, Mode::DirectMl(1), Mode::Cuda, Mode::OpenVino, Mode::GpuEngine] {
        assert_eq!(Mode::parse(&mode.id()), Some(mode));
    }
    assert_eq!(Mode::DirectMl(1).id(), "directml:1");
    for bad in ["", "directml:x", "directml", "openvino:x", "cpu"] {
        assert_eq!(Mode::parse(bad), None, "{bad}");
    }
}

#[test]
fn only_int8_without_the_full_model() {
    let m = machine("no-full", false, true, &["NVIDIA X"]);
    assert_eq!(reason(&m, "cpu-int8"), None);
    for id in ["cpu-full", "directml:0", "cuda", "openvino", "gpu-engine"] {
        assert!(reason(&m, id).unwrap().contains("full-size model"), "{id}");
    }
}

#[test]
fn cuda_needs_its_folder_and_an_nvidia_card() {
    let m = machine("no-cuda", true, false, &["NVIDIA X"]);
    assert!(reason(&m, "cuda").unwrap().contains(r"runtimes\cuda"));
    let m = machine("no-nvidia", true, true, &["Intel Iris"]);
    assert!(reason(&m, "cuda").unwrap().contains("NVIDIA"));
    let m = machine("cuda", true, true, &["Intel Iris", "NVIDIA X"]);
    assert_eq!(reason(&m, "cuda"), None);
}

#[test]
fn one_directml_choice_per_card() {
    let m = machine("cards", true, false, &["Intel Iris", "NVIDIA X"]);
    let cards: Vec<_> = modes::list(&m).into_iter().filter(|c| c.id.starts_with("directml")).collect();
    assert_eq!(cards.len(), 2);
    assert!(cards[1].label.contains("NVIDIA X") && cards[1].unavailable.is_none());
}

#[test]
fn old_settings_still_read() {
    let s: Settings = serde_json::from_str(r#"{"unused_secs":1,"silent_secs":2,"keep_running":false}"#).unwrap();
    assert_eq!(s.run, "cpu-int8");
}

#[test]
fn cuda_needs_cudnn() {
    let mut m = machine("no-cudnn", true, true, &["NVIDIA X"]);
    m.cudnn = None;
    assert!(reason(&m, "cuda").unwrap().contains("cuDNN"));
}

#[test]
fn the_newest_cudnn_for_cuda_12_is_found() {
    let root = folder("cudnn");
    for sub in [r"v9.15\bin\12.9", r"v9.19\bin\12.9\x64", r"v9.19\bin\13.1\x64", r"v9.9\bin\12.0"] {
        fs::create_dir_all(root.join(sub)).unwrap();
        fs::write(root.join(sub).join("cudnn64_9.dll"), "x").unwrap();
    }
    assert_eq!(modes::cudnn_under(&root), Some(root.join(r"v9.19\bin\12.9\x64")));
    assert_eq!(modes::cudnn_under(&root.join("nowhere")), None);
}

#[test]
fn an_elevated_worker_searches_no_folder_a_program_could_add() {
    use std::ffi::OsStr;
    let own = OsStr::new(r"C:\planted;C:\mine");
    let machine = OsStr::new(r"C:\Windows\system32;C:\cuda\bin");
    let cudnn = PathBuf::from(r"C:\Program Files\cudnn");
    let elevated = modes::search_path(true, own, machine, Some(&cudnn));
    assert_eq!(elevated, [cudnn.clone(), r"C:\Windows\system32".into(), r"C:\cuda\bin".into()]);
    let normal = modes::search_path(false, own, machine, Some(&cudnn));
    assert_eq!(normal, [cudnn, r"C:\planted".into(), r"C:\mine".into()]);
}

#[test]
fn openvino_needs_its_folder_and_an_intel_card() {
    let m = machine("no-openvino", true, false, &["Intel Iris"]);
    assert!(reason(&m, "openvino").unwrap().contains(r"runtimes\openvino"));
    fs::create_dir_all(m.helper.join(r"runtimes\openvino")).unwrap();
    fs::write(m.helper.join(r"runtimes\openvino\onnxruntime.dll"), "x").unwrap();
    assert_eq!(reason(&m, "openvino"), None);
    let m2 = Machine { adapters: vec![(0, "NVIDIA X".into())], ..m };
    assert!(reason(&m2, "openvino").unwrap().contains("Intel graphics"));
}
