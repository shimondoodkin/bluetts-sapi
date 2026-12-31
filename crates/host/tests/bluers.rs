//! Proves blue-rs speaks all six languages with the developer models.
//! Needs `scripts/dev-models.ps1` and BLUETTS_SAPI_ORT_DLL.

use std::{fs, path::PathBuf};

fn models() -> PathBuf {
    std::env::var_os("BLUETTS_SAPI_TEST_MODELS").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../dev/models")
    })
}

fn write_wav(path: PathBuf, audio: &[f32]) {
    let data = (audio.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend(b"RIFF");
    out.extend((36 + data).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(44_100u32.to_le_bytes());
    out.extend(88_200u32.to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(data.to_le_bytes());
    for s in audio {
        out.extend(((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    fs::write(path, out).unwrap();
}

#[test]
#[ignore = "needs the developer models"]
fn speaks_each_language() {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../dev/out");
    fs::create_dir_all(&out).unwrap();
    for (lang, text) in [
        ("he", "שלום, מה שלומך?"),
        ("en", "Hello, how are you today?"),
        ("de", "Guten Morgen, wie geht es dir?"),
        ("es", "Buenos días, ¿cómo estás?"),
        ("it", "Buongiorno, come stai?"),
        ("ru", "Привет, как дела?"),
    ] {
        let audio = bluetts_host::smoke(&models(), lang, text).unwrap_or_else(|e| panic!("{lang}: {e:#}"));
        write_wav(out.join(format!("{lang}.wav")), &audio);
        let peak = audio.iter().fold(0f32, |a, s| a.max(s.abs()));
        assert!(audio.len() > 22_050, "{lang}: only {} samples", audio.len());
        assert!(peak > 0.05, "{lang}: peak {peak}");
    }
}
