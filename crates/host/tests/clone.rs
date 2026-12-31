//! A voice made from a recording speaks. Needs `scripts/dev-models.ps1` and
//! BLUETTS_SAPI_ORT_DLL.

use std::{fs, path::PathBuf};

use bluetts_host::{
    panel::{BlueCloner, Panel},
    speak::{BlueSynth, Synth},
};
use bluetts_voices::{Gender, Voice};
use windows_registry::CURRENT_USER;

fn say(synth: &mut BlueSynth, voice: &Voice) -> anyhow::Result<Vec<f32>> {
    let mut audio = Vec::new();
    let text = "The quick brown fox jumps over the lazy dog, and then it rests for a while.";
    synth.synth(text, "en", voice, 1.0, &mut |chunk| {
        audio.extend_from_slice(chunk);
        Ok(())
    })?;
    Ok(audio)
}

fn wav(samples: &[f32]) -> Vec<u8> {
    let data = samples.len() as u32 * 2;
    let mut out = b"RIFF".to_vec();
    out.extend((36 + data).to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    out.extend(44_100u32.to_le_bytes());
    out.extend(88_200u32.to_le_bytes());
    out.extend(b"\x02\0\x10\0data");
    out.extend(data.to_le_bytes());
    for s in samples {
        out.extend(((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    out
}

#[test]
#[ignore = "needs the developer models"]
fn a_voice_made_from_a_recording_speaks() {
    let models = match std::env::var_os("BLUETTS_SAPI_MODELS") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../dev/models"),
    };
    let home = std::env::temp_dir().join(format!("bluetts-clone-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    // The only test in this file, so nothing else reads the variable meanwhile.
    unsafe { std::env::set_var("BLUETTS_SAPI_HOME", &home) };
    let root = format!(r"Software\BlueTTS\Test{}-clone", std::process::id());
    let panel = Panel::new(home.clone(), root.clone());
    let mut synth = BlueSynth::load(&models).unwrap();
    let mut cloner = BlueCloner::new(models);

    let noa = panel.list().into_iter().find(|v| v.id == "noa").unwrap();
    let speech = say(&mut synth, &noa).unwrap();
    let recording = home.join("noa.wav");
    fs::write(&recording, wav(&speech)).unwrap();
    let voice = panel.add(&mut cloner, &recording, "Copy", Gender::Female).unwrap();
    assert!(say(&mut synth, &voice).unwrap().len() > 44_100);

    // A voice file that changes is read again: an id can be used again after
    // its voice was deleted.
    fs::write(home.join("voices").join(&voice.file), "{}").unwrap();
    assert!(say(&mut synth, &voice).is_err());

    fs::write(&recording, wav(&speech[..22_050])).unwrap();
    let e = panel.add(&mut cloner, &recording, "Short", Gender::Female).unwrap_err();
    assert!(format!("{e:#}").contains("at least 1 s"), "{e:#}");

    let _ = CURRENT_USER.remove_tree(&root);
    let _ = fs::remove_dir_all(&home);
}
