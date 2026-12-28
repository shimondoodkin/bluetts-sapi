//! A synthesizer that needs no models: 100 samples of 0.5 per character.
#![allow(dead_code)] // each test file uses part of this

use bluetts_host::speak::Synth;
use bluetts_protocol::{Fragment, SpeakRequest};
use bluetts_voices::{Gender, Voice};

#[derive(Default)]
pub struct FakeSynth {
    pub calls: Vec<String>,
    pub level: f32,
    pub fail: Option<&'static str>,
    pub panic: bool,
    pub delay: std::time::Duration,
}

impl FakeSynth {
    pub fn new() -> Self {
        Self { level: 0.5, ..Default::default() }
    }
}

impl Synth for FakeSynth {
    fn synth(
        &mut self,
        text: &str,
        _lang: &str,
        voice: &Voice,
        _speed: f64,
        on_chunk: &mut dyn FnMut(&[f32]) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        self.calls.push(format!("{}:{text}", voice.id));
        std::thread::sleep(self.delay);
        assert!(!self.panic, "asked to panic");
        if let Some(message) = self.fail {
            anyhow::bail!(message);
        }
        on_chunk(&vec![self.level; 100 * text.chars().count()])
    }
}

pub fn voice(id: &str) -> Voice {
    Voice {
        id: id.into(),
        name: id.into(),
        gender: Gender::Female,
        file: format!("{id}.json"),
        enabled: true,
        speed: 1.0,
        latin_lang: "en".into(),
    }
}

pub fn text(s: &str) -> Fragment {
    Fragment::Text { text: s.into(), src_offset: 0, lang_id: 0, rate: 0, volume: 100 }
}

pub fn request(fragments: Vec<Fragment>) -> SpeakRequest {
    SpeakRequest { rate: 0, volume: 100, fragments }
}
