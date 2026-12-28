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
    /// Chunks per sentence (0 means 1), and how many were made in all.
    pub chunks: usize,
    pub made: usize,
    /// Text that cannot be spoken.
    pub refuses: Option<&'static str>,
    /// Text starting "long" takes this many chunks, each this slow.
    pub long: usize,
    /// Where the words were said: (sample, letters).
    pub said: Vec<(usize, u32)>,
}

impl FakeSynth {
    pub fn new() -> Self {
        Self { level: 0.5, ..Default::default() }
    }
}

impl Synth for FakeSynth {
    fn spoken(&mut self) -> Vec<bluetts_host::align::Spoken> {
        self.said.iter().map(|&(start, letters)| bluetts_host::align::Spoken { start, letters }).collect()
    }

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
        if let Some(word) = self.refuses {
            anyhow::ensure!(!text.contains(word), "no phonemes");
        }
        let long = if text.starts_with("long") { self.long } else { 0 };
        for _ in 0..long.max(self.chunks).max(1) {
            if long > 0 {
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
            self.made += 1;
            on_chunk(&vec![self.level; 100 * text.chars().count()])?;
        }
        Ok(())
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
