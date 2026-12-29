//! Speaks in the mode the user chose, and in the default one when that fails.

use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicU64, Ordering},
};

use bluetts_voices::Voice;

use crate::align::Spoken;
use crate::modes::Mode;
use crate::speak::Synth;

type Maker = Box<dyn FnMut(&Mode) -> anyhow::Result<Box<dyn Synth>> + Send>;

#[derive(Clone, Copy)]
enum Held {
    Default,
    Other,
}

pub struct Router {
    chosen: Arc<Mutex<String>>,
    make: Maker,
    /// The choice the rest of this was built for.
    current: String,
    /// The default mode's synth; kept only while it speaks.
    default: Option<Box<dyn Synth>>,
    other: Option<Box<dyn Synth>>,
    /// The chosen mode does not work; not tried again until the choice changes.
    broken: bool,
    trouble: Arc<Mutex<Option<String>>>,
    /// Which one spoke last.
    spoke: Held,
    count: Arc<AtomicU64>,
}

impl Router {
    /// `chosen` holds a mode id and may change at any time; `make` loads a mode.
    pub fn new(
        chosen: Arc<Mutex<String>>,
        make: impl FnMut(&Mode) -> anyhow::Result<Box<dyn Synth>> + Send + 'static,
    ) -> Self {
        Self {
            chosen,
            make: Box::new(make),
            current: String::new(),
            default: None,
            other: None,
            broken: false,
            trouble: Arc::default(),
            spoke: Held::Default,
            count: Arc::default(),
        }
    }

    /// Why the chosen mode is not the one speaking, if it is not.
    pub fn trouble(&self) -> Arc<Mutex<Option<String>>> {
        self.trouble.clone()
    }

    /// Counts the sentences asked for, so that a speed test can tell it was
    /// disturbed.
    pub fn count(&self) -> Arc<AtomicU64> {
        self.count.clone()
    }

    fn say_why(&self, why: Option<String>) {
        *self.trouble.lock().unwrap_or_else(PoisonError::into_inner) = why;
    }

    fn fail(&mut self, why: &anyhow::Error) {
        eprintln!("run mode {}: {why:#}; speaking on the CPU instead", self.current);
        self.say_why(Some(format!("{why:#}")));
        self.broken = true;
        self.other = None;
    }

    /// Loads what the current choice needs, and says which one is to speak.
    fn prepare(&mut self) -> anyhow::Result<Held> {
        let chosen = self.chosen.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if chosen != self.current {
            self.current = chosen;
            self.other = None;
            self.broken = false;
            self.say_why(None);
        }
        let mode = Mode::parse(&self.current);
        if mode.is_none() && !self.broken {
            let why = anyhow::anyhow!("this version does not know the run mode \"{}\"", self.current);
            self.fail(&why);
        }
        if let Some(mode) = mode.filter(|m| *m != Mode::CpuInt8 && !self.broken) {
            if self.other.is_none() {
                match (self.make)(&mode) {
                    Ok(synth) => {
                        self.other = Some(synth);
                        self.default = None;
                    }
                    Err(why) => self.fail(&why),
                }
            }
            if self.other.is_some() {
                return Ok(Held::Other);
            }
        }
        if self.default.is_none() {
            self.default = Some((self.make)(&Mode::CpuInt8)?);
        }
        Ok(Held::Default)
    }

    fn held(&mut self, which: Held) -> Option<&mut Box<dyn Synth>> {
        match which {
            Held::Default => self.default.as_mut(),
            Held::Other => self.other.as_mut(),
        }
    }
}

impl Synth for Router {
    fn ready(&mut self) -> anyhow::Result<()> {
        self.prepare().map(|_| ())
    }

    fn spoken(&mut self) -> Vec<Spoken> {
        self.held(self.spoke).map(|synth| synth.spoken()).unwrap_or_default()
    }

    fn synth(
        &mut self,
        text: &str,
        lang: &str,
        voice: &Voice,
        speed: f64,
        on_chunk: &mut dyn FnMut(&[f32]) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        self.count.fetch_add(1, Ordering::Relaxed);
        let which = self.prepare()?;
        self.spoke = which;
        let mut heard = false;
        let mut stopped = false;
        let mut pass = |audio: &[f32]| {
            heard = true;
            let taken = on_chunk(audio);
            stopped = taken.is_err();
            taken
        };
        let Some(synth) = self.held(which) else { anyhow::bail!("not loaded") };
        let why = match synth.synth(text, lang, voice, speed, &mut pass) {
            Err(why) if matches!(which, Held::Other) && !stopped => why,
            done => return done,
        };
        // Audio already given cannot be taken back, so it is not said again.
        if heard {
            self.fail(&why);
            return Err(why);
        }
        let alive = synth.ready().is_ok();
        if self.default.is_none() {
            self.default = Some((self.make)(&Mode::CpuInt8)?);
        }
        self.spoke = Held::Default;
        let Some(default) = self.default.as_mut() else { anyhow::bail!("not loaded") };
        let again = default.synth(text, lang, voice, speed, on_chunk);
        // A sentence the default cannot read either is the sentence's fault.
        if again.is_ok() || !alive {
            self.fail(&why);
        } else {
            self.default = None;
        }
        again
    }
}
