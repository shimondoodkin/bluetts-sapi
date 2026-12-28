# Record yourself

**Spec:** docs/superpowers/specs/2026-12-27-bluetts-sapi-design.md ("Settings panel").
Approved 2026-12-29. Built in one session, one reviewer at the end.

## Decisions

- Add voice offers "Record yourself" beside "Choose a recording".
- The person picks a language and one of three casual texts, a few simple words by default
  ("Hello, it's me, come to me!"), or one or two whole sentences for those who read faster. The model uses only
  the sound, not the words.
- The page captures the microphone (WebView2 may ask once), 44.1 kHz mono, without echo
  cancellation, noise suppression or automatic gain. It shows "Wait…" for 1.5 s while the
  microphone settles (recording all the while) and stops by itself 12 s after that.
- The helper checks the take (`host::take`): silence before and after is cut (0.4 s kept before, 0.2 s after);
  refused if the peak is under 0.05 ("too quiet"), over 1% of samples reach 0.99 ("too loud"),
  or less than 1 s is left ("too short").
- The kept take is `take.wav` in the data folder; it is what "Listen" plays and what the voice is
  made from, and it is deleted once the voice is made or the take is dropped, and when the window is closed.

## Tasks

1. `host::take`: `check(samples: &[f32], rate: u32) -> Result<Vec<f32>>`,
   `wav(samples: &[f32], rate: u32) -> Vec<u8>` (also used by preview), `path(home)`,
   `save(home, samples, rate)`, `drop_take(home)`. Tests first.
2. Commands `save_take`, `play_take`, `drop_take`; the page: texts (`ui/texts.js`), recorder
   (`ui/recorder.js`), level bar and timer.
3. Test in the window with Chromium's fake microphone; full suite; review.
