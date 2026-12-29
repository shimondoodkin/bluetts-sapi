mod common;

use std::sync::{Arc, Mutex};

use bluetts_host::modes::Mode;
use bluetts_host::router::Router;
use bluetts_host::speak::Synth;
use bluetts_voices::Voice;

/// What the fakes are told to do and what they did.
#[derive(Default)]
struct World {
    log: Vec<String>,
    /// Modes that cannot load.
    cannot_load: Vec<String>,
    /// Modes that fail before, or after, their first piece of audio.
    fails_early: Vec<String>,
    fails_late: Vec<String>,
    /// No mode can read this.
    unreadable: Option<String>,
}

type Shared = Arc<Mutex<World>>;

struct Fake {
    id: String,
    world: Shared,
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.world.lock().unwrap().log.push(format!("drop {}", self.id));
    }
}

impl Synth for Fake {
    fn synth(
        &mut self,
        text: &str,
        _: &str,
        _: &Voice,
        _: f64,
        on_chunk: &mut dyn FnMut(&[f32]) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        let (early, late, unreadable) = {
            let mut world = self.world.lock().unwrap();
            world.log.push(format!("say {} {text}", self.id));
            let unreadable = world.unreadable.as_deref() == Some(text);
            (world.fails_early.contains(&self.id), world.fails_late.contains(&self.id), unreadable)
        };
        anyhow::ensure!(!early && !unreadable, "the card broke");
        on_chunk(&[1.0])?;
        anyhow::ensure!(!late, "the card broke");
        Ok(())
    }
}

struct Rig {
    router: Router,
    chosen: Arc<Mutex<String>>,
    world: Shared,
}

fn rig(chosen: &str) -> Rig {
    let world = Shared::default();
    let chosen = Arc::new(Mutex::new(chosen.to_owned()));
    let made = world.clone();
    let router = Router::new(chosen.clone(), move |mode: &Mode| {
        let id = mode.id();
        let mut world = made.lock().unwrap();
        world.log.push(format!("load {id}"));
        anyhow::ensure!(!world.cannot_load.contains(&id), "no such card");
        Ok(Box::new(Fake { id, world: made.clone() }) as Box<dyn Synth>)
    });
    Rig { router, chosen, world }
}

impl Rig {
    fn say(&mut self, text: &str) -> (bool, usize) {
        let mut pieces = 0;
        let spoke = self.router.synth(text, "he", &common::voice("noa"), 1.0, &mut |audio| {
            pieces += usize::from(!audio.is_empty());
            Ok(())
        });
        (spoke.is_ok(), pieces)
    }

    fn log(&self) -> Vec<String> {
        std::mem::take(&mut self.world.lock().unwrap().log)
    }

    fn trouble(&self) -> Option<String> {
        self.router.trouble().lock().unwrap().clone()
    }

    fn choose(&mut self, id: &str) {
        *self.chosen.lock().unwrap() = id.into();
    }
}

#[test]
fn the_chosen_mode_speaks() {
    let mut rig = rig("cuda");
    assert_eq!(rig.say("a"), (true, 1));
    assert_eq!(rig.say("b"), (true, 1));
    assert_eq!(rig.log(), ["load cuda", "say cuda a", "say cuda b"]);
    assert_eq!(rig.trouble(), None);
}

#[test]
fn leaving_a_mode_releases_it() {
    let mut rig = rig("cuda");
    rig.say("a");
    rig.choose("cpu-full");
    rig.router.ready().unwrap();
    rig.say("b");
    assert_eq!(rig.log(), ["load cuda", "say cuda a", "drop cuda", "load cpu-full", "say cpu-full b"]);
    rig.choose("cpu-int8");
    rig.say("c");
    assert_eq!(rig.log(), ["drop cpu-full", "load cpu-int8", "say cpu-int8 c"]);
    rig.choose("cuda");
    rig.say("d");
    assert_eq!(rig.log(), ["load cuda", "drop cpu-int8", "say cuda d"]);
}

#[test]
fn a_mode_that_cannot_load_speaks_on_int8_and_says_why() {
    let mut rig = rig("cuda");
    rig.world.lock().unwrap().cannot_load.push("cuda".into());
    assert_eq!(rig.say("a"), (true, 1));
    assert_eq!(rig.say("b"), (true, 1));
    assert_eq!(rig.log(), ["load cuda", "load cpu-int8", "say cpu-int8 a", "say cpu-int8 b"]);
    assert!(rig.trouble().unwrap().contains("no such card"));
}

#[test]
fn a_failing_mode_speaks_the_sentence_again_on_int8() {
    let mut rig = rig("cuda");
    rig.world.lock().unwrap().fails_early.push("cuda".into());
    assert_eq!(rig.say("a"), (true, 1));
    rig.say("b");
    assert_eq!(
        rig.log(),
        ["load cuda", "say cuda a", "load cpu-int8", "say cpu-int8 a", "drop cuda", "say cpu-int8 b"]
    );
    assert!(rig.trouble().unwrap().contains("the card broke"));
}

#[test]
fn a_mode_failing_partway_is_said_again_on_int8_and_heard_once() {
    let mut rig = rig("cuda");
    rig.world.lock().unwrap().fails_late.push("cuda".into());
    assert_eq!(rig.say("a"), (true, 1));
    assert_eq!(rig.log(), ["load cuda", "say cuda a", "load cpu-int8", "say cpu-int8 a", "drop cuda"]);
    assert!(rig.trouble().is_some());
}

#[test]
fn a_sentence_nothing_can_read_is_not_the_modes_fault() {
    let mut rig = rig("cuda");
    rig.world.lock().unwrap().unreadable = Some("x".into());
    assert_eq!(rig.say("x"), (false, 0));
    assert_eq!(rig.say("b"), (true, 1));
    assert_eq!(rig.trouble(), None);
    assert!(rig.log().contains(&"say cuda b".to_owned()));
}

#[test]
fn stopping_is_not_a_failure() {
    let mut rig = rig("cuda");
    let stopped = rig.router.synth("a", "he", &common::voice("noa"), 1.0, &mut |_| anyhow::bail!("cancelled"));
    assert!(stopped.is_err());
    rig.say("b");
    assert_eq!(rig.log(), ["load cuda", "say cuda a", "say cuda b"]);
    assert_eq!(rig.trouble(), None);
}

#[test]
fn an_unknown_mode_speaks_on_int8() {
    let mut rig = rig("quantum");
    assert_eq!(rig.say("a"), (true, 1));
    assert!(rig.trouble().unwrap().contains("quantum"));
}

#[test]
fn a_failed_mode_is_tried_again_after_the_choice_changes() {
    let mut rig = rig("cuda");
    rig.world.lock().unwrap().cannot_load.push("cuda".into());
    rig.say("a");
    rig.world.lock().unwrap().cannot_load.clear();
    rig.choose("cpu-int8");
    rig.say("b");
    rig.choose("cuda");
    rig.log();
    rig.say("c");
    assert_eq!(rig.log(), ["load cuda", "drop cpu-int8", "say cuda c"]);
    assert_eq!(rig.trouble(), None);
}

#[test]
fn stopping_the_second_try_still_blames_the_mode() {
    let mut rig = rig("cuda");
    rig.world.lock().unwrap().fails_early.push("cuda".into());
    let world = rig.world.clone();
    let stopped = rig.router.synth("a", "he", &common::voice("noa"), 1.0, &mut |_| {
        // Stop arrives once the CPU has taken over.
        anyhow::ensure!(!world.lock().unwrap().log.iter().any(|l| l == "say cpu-int8 a"), "cancelled");
        Ok(())
    });
    assert!(stopped.is_err());
    assert!(rig.trouble().is_some());
}
