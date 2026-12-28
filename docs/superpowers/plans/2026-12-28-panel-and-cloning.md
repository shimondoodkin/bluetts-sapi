# Settings Panel and Voice Cloning Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A tray icon and settings window in the helper where the user adds a voice from a recording, previews, renames, deletes and switches voices, and sets how long the helper stays. Programs see the changes without an administrator prompt.

**Architecture:** All panel work lives in a library module (`host::panel`) with no window code, so it is tested directly. `bluetts-host.exe` becomes a Tauri 2 app: the pipe server moves to its own thread, the tray and window are a thin layer of commands over `panel`, and the page is plain HTML and JavaScript with no build step.

**Tech Stack:** Rust 2024, Tauri 2 (`tray-icon` feature), `blue_rs::clone::ReferenceEncoder`, `windows` 0.58, the existing crates.

**Spec:** docs/superpowers/specs/2026-12-27-bluetts-sapi-design.md ("Settings panel", "Helper lifetime", "Voice list", "Errors"). Run modes and model download are later plans; the panel has no section for them yet.

## Global Constraints

- Changing voices never needs an administrator prompt: everything is under `%LOCALAPPDATA%\BlueTTS` and `HKCU`.
- A voice's ID is fixed when it is created; renaming changes only the display name.
- 15 built-in voices; only `noa` (female) and `adam` (male) on at first. Built-in voices can be switched off, never deleted.
- Recordings: WAV, MP3, FLAC, OGG or M4A; under 1 s or unreadable saves nothing and says why; only about the first 9 s are used.
- The add-voice screen says: "Use only voices you have permission to copy."
- Waits: no program connected 30 s / 2 min (default) / 10 min / never; connected but silent 2 min / 10 min (default) / 1 hour / never. "Keep always running" (off by default) sets both to never and starts the helper at sign-in.
- Licences shown in the panel, from the bundle's `LICENSES.md`, attributing RenikudPlus.
- Speaking must keep working when the window or tray cannot be created (no WebView2).
- No new model downloads: `reference_encoder.onnx` comes from `..\bluetts-models\onnx`, voices from `..\MamboTTS\crates\mambotts-registry\shipped\voices`.
- No attribution lines in commits.

## Review Focus

1. A Hebrew or duplicate voice name: the voice is added with its own safe ID, and both show in programs.
2. A very large recording (an hour of MP3, or a huge non-audio file): a message, not a frozen or crashed helper.
3. A voice deleted or switched off while a program holds it: the program gets a SAPI error for it and keeps working with other voices.
4. `voices.json` or `settings.json` damaged by hand: the panel opens with defaults and never overwrites a file it could not read without keeping a copy.
5. WebView2 missing or the tray failing: speech still works and the log says why.

---

### Task 1: Built-in voices and the cloning model

**Files:**
- Modify: `crates/voices/src/lib.rs`, `scripts/dev-models.ps1`
- Test: in `crates/voices/src/lib.rs`

**Interfaces:**
- Produces: `pub const BUILT_IN: [(&str, &str, Gender); 15]` (id, name, gender); `pub fn is_built_in(id: &str) -> bool`; `load` always contains every built-in voice.

Female: noa, lily, maya, emma, sara, shira, tamar, yael. Male: adam, daniel, ariel, david, ethan, jonathan, michael.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_new_catalog_has_every_built_in_voice_with_two_on() {
    let c = load(&dir("builtin"));
    assert_eq!(c.voices.len(), 15);
    let on: Vec<_> = c.voices.iter().filter(|v| v.enabled).map(|v| v.id.as_str()).collect();
    assert_eq!(on, ["noa", "adam"]);
}

#[test]
fn a_saved_catalog_keeps_its_choices_and_gains_missing_built_ins() {
    let home = dir("gains");
    let mut c = load(&home);
    c.voices.retain(|v| v.id == "noa");
    c.voices[0].enabled = false;
    save(&home, &c).unwrap();
    let again = load(&home);
    assert_eq!(again.voices.len(), 15);
    assert!(!again.voices.iter().find(|v| v.id == "noa").unwrap().enabled);
    assert!(!again.voices.iter().find(|v| v.id == "lily").unwrap().enabled);
}
```

Update `missing_catalog_gives_noa_and_adam` to filter enabled voices.

- [ ] **Step 2: Run** `cargo test -p bluetts-voices` — Expected: the two new tests FAIL (2 voices, not 15).
- [ ] **Step 3: Implement** `BUILT_IN`, `is_built_in`, and the merge in `load` (saved order first, missing built-ins after, off).
- [ ] **Step 4: Extend `dev-models.ps1`**: add all 15 `voices/<id>.json` (copied from `..\MamboTTS\crates\mambotts-registry\shipped\voices` when present) and `reference_encoder.onnx` to the wanted list. The registry entry for the encoder is `BLUE_REFERENCE_ENCODER`, matched by the existing `blue_file!` pattern.
- [ ] **Step 5: Run** `pwsh -File scripts/dev-models.ps1` — Expected: "35 files verified" with no "downloading" lines; then `cargo test -p bluetts-voices` PASS.
- [ ] **Step 6: Commit** "Offer all fifteen built-in voices".

### Task 2: Settings file and live waits

**Files:**
- Create: `crates/host/src/settings.rs`
- Modify: `crates/host/src/lifetime.rs`, `crates/host/src/lib.rs`

**Interfaces:**
- Produces: `pub struct Settings { pub unused_secs: Option<u64>, pub silent_secs: Option<u64>, pub keep_running: bool }` (defaults 120, 600, false); `settings::load(home) -> Settings` (never fails; an unreadable file is kept as `settings.json.bad`); `settings::save(home, &Settings) -> io::Result<()>`; `Settings::waits(&self) -> Waits`; `Lifetime::set_waits(&mut self, Waits, now)`; `settings::set_start_at_sign_in(root: &Key, exe: &Path, on: bool)` writing `Software\Microsoft\Windows\CurrentVersion\Run\BlueTTS` = `"<exe>" --background`.

- [ ] **Step 1: Write the failing tests:** `defaults_are_two_and_ten_minutes` (load of an empty folder equals the defaults); `keep_running_means_never` (`waits()` gives `None, None` whatever the seconds say); `a_damaged_file_is_kept_aside` (write `{`, load, assert defaults and that `settings.json.bad` holds `{`); `shorter_waits_apply_at_once` (a `Lifetime` 60 s quiet: `should_exit` false, then `set_waits` with `unused: 30 s`, true); `sign_in_entry_is_written_and_removed` (under `HKCU\Software\BlueTTS\Test<pid>` as root, value is `"C:\x\bluetts-host.exe" --background`, gone after `false`).
- [ ] **Step 2: Run** `cargo test -p bluetts-host settings lifetime` — Expected: compile errors for the missing items.
- [ ] **Step 3: Implement.** Save by temporary file and rename, as `voices::save` does.
- [ ] **Step 4: Run** the same — Expected: PASS.
- [ ] **Step 5: Commit** "Keep the helper's settings".

### Task 3: Panel operations on voices

**Files:**
- Create: `crates/host/src/panel.rs`
- Test: `crates/host/tests/panel.rs`

**Interfaces:**
- Consumes: `bluetts_voices::{load, save, is_built_in, tokens::sync}`.
- Produces: `pub struct Panel { home: PathBuf, token_root: String }`; `Panel::new(home, token_root)`; `list() -> Vec<Voice>`; `set_enabled(id, bool)`, `rename(id, name)`, `set_speed(id, f32)`, `set_latin(id, lang)`, `delete(id)`, each `-> anyhow::Result<()>`. Every change saves the catalog and mirrors the tokens. A mutex inside serialises changes. A damaged `voices.json` is copied to `voices.json.bad` before the first save.

- [ ] **Step 1: Write the failing tests** (temporary home; token root `Software\BlueTTS\Test<pid>-<name>`, removed afterwards):
  - `switching_a_voice_on_lists_it_for_programs`: `set_enabled("lily", true)`; the token key `lily` exists.
  - `renaming_keeps_the_id`: `rename("noa", "נועה")`; list has id `noa` with name `נועה`; token default value `BlueTTS נועה`.
  - `a_built_in_voice_cannot_be_deleted`: `delete("noa")` is an error naming "built-in"; still listed.
  - `deleting_a_cloned_voice_removes_file_and_token`.
  - `speed_is_kept_within_bounds`: `set_speed("noa", 9.0)` stores 2.0, `0.0` stores 0.5, NaN stores 1.0.
  - `empty_names_are_refused`: `rename("noa", "  ")` is an error.
  - `unknown_latin_language_is_refused`: only `en de es it ru`.
  - `a_damaged_catalog_is_kept_before_saving`.
- [ ] **Step 2: Run** `cargo test -p bluetts-host --test panel` — Expected: compile error, no `panel`.
- [ ] **Step 3: Implement** `panel.rs`.
- [ ] **Step 4: Run** the same — Expected: 8 passed.
- [ ] **Step 5: Commit** "Change voices from the helper".

### Task 4: Add a voice from a recording

**Files:**
- Modify: `crates/host/src/panel.rs`
- Test: `crates/host/tests/panel.rs`, `crates/host/tests/clone.rs`

**Interfaces:**
- Produces: `pub trait Cloner: Send { fn style(&mut self, bytes: Vec<u8>, extension: Option<&str>) -> anyhow::Result<serde_json::Value>; }`; `BlueCloner::new(models: PathBuf)` over `ReferenceEncoder::from_dir` + `voice_payload`; `Panel::add(&self, cloner: &mut dyn Cloner, recording: &Path, name: &str, gender: Gender) -> anyhow::Result<Voice>`.
- ID: the name's ASCII letters and digits, lowercased, else `voice`; `-2`, `-3`… until unused (built-ins included). The style goes to `home\voices\<id>.json`, then the catalog.
- Refused before decoding: files over 100 MB.

- [ ] **Step 1: Write the failing tests** with a fake `Cloner`: `a_hebrew_name_gets_a_safe_id` (id `voice`, name kept, enabled, file `voice.json`, token present); `the_same_name_twice_gives_two_voices` (ids `dana`, `dana-2`); `a_name_like_a_built_in_does_not_replace_it` (`Noa` → `noa-2`); `a_failed_recording_saves_nothing` (cloner errors; no file, catalog unchanged); `a_huge_file_is_refused_before_it_is_read` (sparse 101 MB file; the fake cloner is never called).
- [ ] **Step 2: Run** `cargo test -p bluetts-host --test panel` — Expected: compile error, no `add`.
- [ ] **Step 3: Implement** `Cloner`, `BlueCloner`, `add`.
- [ ] **Step 4: Run** the same — Expected: PASS.
- [ ] **Step 5: Write the real-model test** `clone.rs` (ignored by default): speak a sentence with `noa` to a WAV in a temporary folder, `add` it as "Copy", then speak with the new voice and assert more than 1 s of audio; a 0.5 s WAV is refused with a message containing "second".
- [ ] **Step 6: Run** `cargo test -p bluetts-host --test clone -- --include-ignored` — Expected: PASS.
- [ ] **Step 7: Commit** "Make a voice from a recording".

### Task 5: Preview

**Files:**
- Create: `crates/host/src/preview.rs`

**Interfaces:**
- Consumes: `speak::speak`, `Synth`.
- Produces: `preview::wav(synth: &Mutex<dyn Synth>, voice: &Voice) -> anyhow::Result<Vec<u8>>` (a 44.1 kHz mono 16-bit WAV of one sentence in Hebrew and one in the voice's Latin language); `preview::play(wav: Vec<u8>)` and `preview::stop()` using `PlaySoundW` with `SND_MEMORY | SND_ASYNC`, keeping the buffer alive until stopped.

- [ ] **Step 1: Write the failing tests:** `a_preview_is_a_wav_of_both_sentences` (with `FakeSynth`: RIFF header, data length equals header, synth called with a Hebrew and an English text); `a_voice_the_engine_cannot_speak_gives_the_reason`.
- [ ] **Step 2: Run** `cargo test -p bluetts-host preview` — Expected: compile error.
- [ ] **Step 3: Implement.** It takes the same turn queue as programs, so a preview waits its sentence.
- [ ] **Step 4: Run** the same — Expected: PASS.
- [ ] **Step 5: Commit** "Preview a voice".

### Task 6: Tray, window and single instance

**Files:**
- Modify: `crates/host/Cargo.toml`, `crates/host/src/main.rs`, `crates/host/src/server.rs`, `crates/protocol/src/lib.rs`, `scripts/stage.ps1`
- Create: `crates/host/build.rs`, `crates/host/tauri.conf.json`, `crates/host/icons/icon.ico` (drawn by a script, our own), `crates/host/src/app.rs`

**Interfaces:**
- Produces: `Request::Show`; `server::Service { pub lifetime: Arc<Mutex<Lifetime>>, pub show: Arc<dyn Fn() + Send + Sync> }`; `serve(name, synth, service: Service)`.
- `bluetts-host.exe`: no argument or `--background` serves silently (the DLL starts it with none); `--settings` also opens the window. If another helper already serves, `--settings` sends `Request::Show` to it and exits.
- The window open counts as `busy`. Closing it leaves the tray. Tray menu: Settings, Quit. Quit stops at once.

- [ ] **Step 1: Write the failing tests** in `tests/server.rs`: `show_calls_the_hook` (send `Request::Show`, the flag is set within 1 s); `a_busy_lifetime_keeps_serving` (call `busy()` on the shared lifetime, waits 200 ms, still accepting after 600 ms, exits after `idle()`). Update existing tests to the `Service` argument.
- [ ] **Step 2: Run** `cargo test -p bluetts-host --test server` — Expected: compile errors.
- [ ] **Step 3: Implement** the protocol message and `Service`; run the tests — Expected: PASS.
- [ ] **Step 4: Add Tauri**: server on its own thread; `app::run` on the main thread; if building the app or tray fails, log it and join the server thread. When the server returns, `AppHandle::exit`. Keep the app alive with no window (`prevent_exit`). Set start-at-sign-in from the settings at launch.
- [ ] **Step 5: Run** `cargo build --release -p bluetts-host`, `scripts/stage.ps1`, `dev\bin\bluetts-host.exe --settings` — Expected: a tray icon and an empty window titled "BlueTTS"; a second `--settings` focuses the same window; no second process stays.
- [ ] **Step 6: Run** `scripts/sapi-test.ps1 -Action All -Local` — Expected: all PASS with the new helper.
- [ ] **Step 7: Commit** "Give the helper a tray icon and a window".

### Task 7: The page

**Files:**
- Create: `crates/host/ui/index.html`, `crates/host/ui/panel.js`, `crates/host/ui/panel.css`
- Modify: `crates/host/src/app.rs`, `README.md`

**Interfaces:**
- Consumes: `Panel`, `BlueCloner`, `preview`, `settings`.
- Produces: commands `voices`, `set_enabled`, `rename`, `set_speed`, `set_latin`, `delete`, `pick_recording` (native file dialog, returns the path), `add_voice`, `preview_voice`, `stop_preview`, `get_settings`, `set_settings`, `licences`. Each returns `Result<_, String>`; long ones run off the main thread and count as `busy`.
- Sections: **Voices** (on/off, preview, speed 0.5–2, Latin language, rename, delete for added voices with a confirm), **Add voice** (file, name, male/female, the permission note, preview, save or discard), **General** (two waits, keep always running, licences). Text direction is automatic per field (`dir="auto"`).

- [ ] **Step 1: Write the commands** as one-line calls into the library; any logic found here moves into `panel.rs` with a test first.
- [ ] **Step 2: Write the page.** Errors show beside the control that caused them.
- [ ] **Step 3: Run** `cargo test --release --workspace -- --include-ignored` — Expected: all PASS.
- [ ] **Step 4: Check by hand** (with screenshots): switch Lily on and see her in a program's voice list; add a voice from a WAV; preview it; rename it to Hebrew; delete it; set "keep running" and check the Run key, then unset it.
- [ ] **Step 5: README**: how to open the settings and add a voice.
- [ ] **Step 6: Commit** "Add the settings page".
