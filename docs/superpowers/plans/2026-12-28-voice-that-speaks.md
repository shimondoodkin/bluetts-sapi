# Voice That Speaks Implementation Plan (plan 1 of 4)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Two BlueTTS voices (Noa, Adam) that speak through SAPI 5 in 32-bit and 64-bit programs, on the CPU with the int8 model, served by a helper that starts and exits by itself.

**Architecture:** A thin COM DLL (voice enumerator and `ISpTTSEngine`) talks over a per-user named pipe to a 64-bit helper, which runs `blue-rs`. The voice catalog is a JSON file mirrored into `HKCU` token keys.

**Tech Stack:** Rust 2024 (toolchain 1.97), `windows` 0.58, `blue-rs` (git), `ort` 2.0.0-rc.11 with `load-dynamic`, serde_json.

**Spec:** `docs/superpowers/specs/2026-12-27-bluetts-sapi-design.md`

**Later plans (not in this one):** 2: settings panel, tray icon, voice cloning. 3: run modes, worker processes, runtime installers. 4: our Hugging Face repository, downloader, app installer, offline guide.

## Global Constraints

- Targets: `x86_64-pc-windows-msvc` for everything; `i686-pc-windows-msvc` also for the DLL.
- The DLL links no ONNX Runtime, no `blue-rs`, and loads no model. No panic crosses a COM boundary.
- `blue-rs`: `git = "https://github.com/maxmelichov/MamboTTS"`, `rev = "4cb4d479065241df852f7f6439b9855ece77dc9e"`. If it needs a change, make it in a pinned fork.
- Audio: 44.1 kHz, 16-bit, mono. Step model: int8 on CPU.
- Languages: he, en, de, es, it, ru.
- Engine CLSID `{C8711049-BCA1-47EB-BFA0-A5D626E74FED}`; enumerator CLSID `{2588FBFE-9930-4F34-B73F-FD2EA39FFD50}`. The old LightBlue registration is left alone.
- Listing voices never starts the helper and never returns an error.
- Data folder `%LOCALAPPDATA%\BlueTTS`: `voices.json`, `voices\`, `models\`, `log.txt`. `BLUETTS_HOME` overrides it (tests).
- Exit waits: 120 s with no program connected, 600 s with programs connected but silent.
- Reference code to copy from: `..\lightblue-sapi\src\sapi\` (vtables, `SPVSTATE`, events, `GetOutputFormat`), whose method order and struct sizes are known to work.

## Decisions that refine the spec

- Voice tokens are `HKCU\Software\BlueTTS\Voices\<id>` keys opened with `ISpObjectToken::SetId`, mirrored from `voices.json`, instead of in-memory data keys. No custom `ISpDataKey` is needed and saved token IDs reopen directly. Task 3 updates the spec line.
- A language set by the program applies to Latin-script text only; Hebrew letters are always read as Hebrew and Cyrillic as Russian.

## Review Focus

1. Text that is only punctuation, emoji or spaces: success with no audio (Tasks 5, 6).
2. A screen reader aborting mid-paragraph and speaking again at once: the second request is not delayed by the rest of the first (Task 8).
3. Emoji or niqqud before a word: highlight offsets are still right in UTF-16 (Task 5).
4. Helper missing, crashed mid-speech, or models absent: a SAPI error in bounded time, never a hung program (Task 9).
5. Two programs speaking at once: both finish, sentences take turns, neither gets the other's audio (Task 8).

## File structure

```
Cargo.toml                    workspace
crates/protocol/src/lib.rs    message types and framing
crates/voices/src/lib.rs      catalog, defaults
crates/voices/src/tokens.rs   HKCU mirroring (Windows)
crates/sapi-dll/src/{lib,com,enumerator,engine,client}.rs
crates/host/src/{main,text,speak,server,lifetime}.rs
scripts/{dev-models.ps1,sapi-test.ps1,register.ps1}
```

---

### Task 1: Workspace, developer models, and `blue-rs` speaking six languages

**Files:** Create `Cargo.toml`, `.gitignore` (`target/`, `dev/`), `crates/host/{Cargo.toml,src/main.rs,src/lib.rs}`, `crates/host/tests/bluers.rs`, `scripts/dev-models.ps1`.

**Interfaces:**
- Produces: a model folder `dev/models/` in the layout `blue-rs` reads: `duration_predictor_style.onnx`, `text_encoder.onnx`, `vector_estimator.int8.onnx`, `vocoder.onnx`, `vocab.json`, `tts.json`, `voices/{noa,adam}.json`, `polyg2p/*`, `renikud-plus.onnx`; env `BLUETTS_TEST_MODELS` and `BLUETTS_ORT_DLL`.

- [ ] **Step 1: Write `scripts/dev-models.ps1`.** It copies the graphs from `..\bluetts-models\onnx`, downloads `voices/`, `frontend/polyg2p_data/` from `notmax123/BlueV3-onnx` revision `d0a0270e60b96d5066cfe7ebed1f7c2872361c43`, `model_int8.onnx` (saved as `renikud-plus.onnx`) from `notmax123/RenikudPlus` revision `679c56ca449d41873fb8ff7711ddf7563d28198f`, and `vector_estimator.int8.onnx` if absent. It checks each file against the SHA-256 in `..\MamboTTS\crates\mambotts-registry\src\lib.rs`. About 350 MB; state the total before downloading.
- [ ] **Step 2: Run it.** Expected: all hashes match.
- [ ] **Step 3: Write the failing test** `speaks_each_language` (`#[ignore]`, needs models): for `("he","שלום, מה שלומך?")`, `("en","Hello, how are you today?")`, `("de","Guten Morgen, wie geht es dir?")`, `("es","Buenos días, ¿cómo estás?")`, `("it","Buongiorno, come stai?")`, `("ru","Привет, как дела?")` call `smoke(models, lang, text) -> anyhow::Result<Vec<f32>>`; assert `len > 22050` and peak `> 0.05`; write each WAV to `dev/out/<lang>.wav`.
- [ ] **Step 4: Run** `cargo test -p bluetts-host --release -- --ignored speaks_each_language`. Expected: FAIL, `smoke` not found.
- [ ] **Step 5: Implement `smoke`** in `crates/host/src/lib.rs`, following `blue-rs/examples/speak.rs`. Add `ort = { version = "=2.0.0-rc.11", features = ["load-dynamic"] }` so features unify; set `ORT_DYLIB_PATH` from `BLUETTS_ORT_DLL` (use `..\phonikud-tts-sapi\ort-directml-1.24.3\lib\onnxruntime.dll`).
- [ ] **Step 6: Run the test again.** Expected: PASS. Send the six WAVs to the user to listen.
- [ ] **Step 7: Commit** `Add workspace and prove blue-rs speaks six languages`.

**Gate:** if `blue-rs` cannot build or a language is wrong in a way a fork cannot fix, stop and revisit the design.

### Task 2: Voice catalog

**Files:** Create `crates/voices/{Cargo.toml,src/lib.rs,src/tokens.rs}`; tests in-module.

**Interfaces:**
```rust
pub struct Voice { pub id: String, pub name: String, pub gender: Gender, pub file: String,
                   pub enabled: bool, pub speed: f32, pub latin_lang: String }
pub enum Gender { Female, Male }
pub struct Catalog { pub voices: Vec<Voice> }
pub fn home() -> PathBuf;                         // BLUETTS_HOME or %LOCALAPPDATA%\BlueTTS
pub fn load(home: &Path) -> Catalog;              // never fails
pub fn save(home: &Path, c: &Catalog) -> std::io::Result<()>;  // write temp, rename
pub fn tokens::sync(c: &Catalog, root: &str, engine_clsid: &str) -> windows::core::Result<()>;
pub const tokens::ROOT: &str = r"Software\BlueTTS\Voices";
```

- [ ] **Step 1: Write failing tests:** `missing_catalog_gives_noa_and_adam` (ids `noa`,`adam`; genders Female, Male; enabled; speed 1.0; latin_lang `en`); `bad_entry_is_skipped` (one valid and one entry without `id` → 1 voice); `garbage_file_gives_defaults`; `save_then_load_round_trips`; `sync_writes_enabled_only_and_removes_stale` (use a test root under `HKCU\Software\BlueTTS\Test<pid>`, delete after).
- [ ] **Step 2: Run** `cargo test -p bluetts-voices`. Expected: FAIL to compile.
- [ ] **Step 3: Implement.** Each key: default value `BlueTTS <name>`, `CLSID` = engine CLSID, subkey `Attributes` with `Name`, `Gender`, `Age`=`Adult`, `Vendor`=`BlueTTS`, `Language`=`40D;409;407;40A;410;419`. A `voices.json` that exists but lists no voices stays empty.
- [ ] **Step 4: Run tests.** Expected: PASS.
- [ ] **Step 5: Commit** `Add voice catalog and token mirroring`.

### Task 3: Enumerator DLL, visible in 32-bit and 64-bit programs

**Files:** Create `crates/sapi-dll/{Cargo.toml,src/lib.rs,src/com.rs,src/enumerator.rs}`, `scripts/register.ps1`, `scripts/sapi-test.ps1`. Modify the spec's "Voice list" section.

**Interfaces:**
- Consumes: `voices::{load, home, tokens::sync}`.
- Produces: `bluetts_sapi.dll` exporting `DllGetClassObject`, `DllCanUnloadNow`, `DllRegisterServer`, `DllUnregisterServer`; `com::ENGINE_CLSID`, `com::ENUM_CLSID`.

- [ ] **Step 1: Write the failing check** `scripts/sapi-test.ps1 -Action List`: `(New-Object -ComObject SAPI.SpVoice).GetVoices()` descriptions must include `BlueTTS Noa` and `BlueTTS Adam`; exit 1 otherwise.
- [ ] **Step 2: Run it** with `pwsh` and with `$env:SystemRoot\SysWOW64\WindowsPowerShell\v1.0\powershell.exe`. Expected: both FAIL.
- [ ] **Step 3: Implement.** Register `HKLM\SOFTWARE\Microsoft\Speech\Voices\TokenEnums\BlueTTS` (`CLSID` = enumerator) and both classes (`InprocServer32`, `ThreadingModel`=`Both`). The enumerator class factory: load the catalog, `tokens::sync` (ignore errors), build an `ISpObjectTokenEnumBuilder` (`CLSID_SpObjectTokenEnum`), `SetAttribs(null,null)`, add one `SpObjectToken` per enabled voice via `SetId(null, "HKEY_CURRENT_USER\\Software\\BlueTTS\\Voices\\<id>", false)`, and return the builder's `IEnumSpObjectTokens`. Any failure returns an empty enumerator.
- [ ] **Step 4: Build both targets** (`rustup target add i686-pc-windows-msvc` first) and register with `scripts/register.ps1` (needs an elevated prompt: ask the user to run it; it calls the 64-bit and the SysWOW64 `regsvr32`).
- [ ] **Step 5: Run the check in both shells.** Expected: PASS.
- [ ] **Step 6: Ask the user to confirm** the two voices appear in Balabolka and Windows speech settings (Control Panel).
- [ ] **Step 7: Commit** `List BlueTTS voices through a SAPI token enumerator`.

**Gate:** if the voices do not appear in 32-bit programs or Balabolka, fall back to `HKLM\...\Voices\Tokens` entries written with an administrator prompt, and update the spec before continuing.

### Task 4: Protocol

**Files:** Create `crates/protocol/{Cargo.toml,src/lib.rs}`.

**Interfaces:**
```rust
pub const VERSION: u32 = 1;
pub fn pipe_name() -> String;   // \\.\pipe\bluetts-<user SID>, or BLUETTS_PIPE
pub enum Request { Hello { version: u32, voice_id: String }, Speak(SpeakRequest) }
pub struct SpeakRequest { pub rate: i32, pub volume: u32, pub fragments: Vec<Fragment> }
pub enum Fragment { Text { text: String, src_offset: u32, lang_id: u16, rate: i32, volume: u32 },
                    Bookmark { name: String }, Silence { ms: u32 } }
pub enum Reply { Audio(Vec<u8>), Word { src_offset: u32, len: u32, byte_offset: u64 },
                 Bookmark { name: String, byte_offset: u64 }, Done, Error(String) }
pub fn write_frame<T: Frame>(w: &mut impl Write, m: &T) -> io::Result<()>;
pub fn read_frame<T: Frame>(r: &mut impl Read) -> io::Result<T>;
```
Frame: `u32` LE length, one kind byte, payload (JSON; raw bytes for `Audio`). Length above 16 MiB is `InvalidData`.

- [ ] **Step 1: Write failing tests:** `round_trips_every_message` (Hebrew text included), `audio_is_not_json_encoded` (frame length = 1 + payload), `oversize_length_is_rejected`, `truncated_frame_is_unexpected_eof`.
- [ ] **Step 2: Run** `cargo test -p bluetts-protocol`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `Add pipe protocol`.

### Task 5: Text planning

**Files:** Create `crates/host/src/text.rs`.

**Interfaces:**
```rust
pub struct Sentence { pub text: String, pub words: Vec<Word>, pub lang: &'static str }
pub struct Word { pub src_offset: u32, pub len: u32, pub weight: u32 }   // UTF-16 units
pub fn sentences(text: &str, src_offset: u32, lang_id: u16, latin_lang: &str) -> Vec<Sentence>;
pub fn word_starts(words: &[Word], total_samples: usize) -> Vec<usize>;
pub fn speed(base: f32, sapi_rate: i32) -> f64;   // base * 3^(rate/10), rate clamped to -10..=10
```

- [ ] **Step 1: Write failing tests:**
  - `splits_on_sentence_end`: `"One two three. Four five six!"` → 2 sentences.
  - `short_fragment_joins_neighbour`: `"Yes. I can do that."` → 1; `"I can do that. Yes."` → 1.
  - `decimal_point_does_not_split`: `"It costs 3.5 dollars today."` → 1.
  - `offsets_are_utf16`: for `"😀 hi there friend"` with `src_offset` 10, first word `hi` has `src_offset` 13.
  - `niqqud_stays_in_word`: `"שָׁלוֹם לָכֶם חֲבֵרִים"` → 3 words whose `len` equals their UTF-16 length.
  - `nothing_to_say`: `""`, `"   "`, `"... !?"`, `"😀"` → empty.
  - `language`: Hebrew text with `lang_id` 0x409 → `he`; Cyrillic → `ru`; `"Hallo du da"` with 0x407 → `de`; with 0 and latin `it` → `it`.
  - `word_starts_are_proportional`: weights 1,3 over 400 → `[0,100]`.
  - `rate`: `speed(1.0,10) == 3.0`, `speed(1.0,0) == 1.0`, `speed(1.0,-99) ≈ 0.333`.
- [ ] **Step 2: Run** `cargo test -p bluetts-host text::`. Expected: FAIL.
- [ ] **Step 3: Implement.** Split after `. ! ? … ; ׃` when followed by space or end, and on newlines. Join sentences with under 3 words to the next one, or to the previous if last.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `Add sentence splitting, language choice and word timing`.

### Task 6: Speaking

**Files:** Create `crates/host/src/speak.rs`; test `crates/host/tests/speak.rs`.

**Interfaces:**
```rust
pub trait Synth: Send { fn synth(&mut self, text: &str, lang: &str, voice: &Voice, speed: f64,
    on_chunk: &mut dyn FnMut(&[f32]) -> anyhow::Result<()>) -> anyhow::Result<()>; }
pub struct BlueSynth;  impl BlueSynth { pub fn load(models: &Path) -> anyhow::Result<Self>; }
pub fn speak(synth: &Mutex<dyn Synth>, voice: &Voice, req: &SpeakRequest,
    out: &mut dyn FnMut(Reply) -> io::Result<()>) -> io::Result<()>;
```
The lock is taken per sentence, never held across sentences. An `out` error stops at once and is returned. The voice file is `models/voices/<file>`, else `home/voices/<file>`.

- [ ] **Step 1: Write failing tests** with a `FakeSynth` returning 100 samples per character: `events_precede_their_audio_and_offsets_increase`; `bookmark_offset_is_bytes_written_so_far`; `silence_500ms_writes_44100_bytes`; `volume_50_halves_samples`; `punctuation_only_sends_done_without_audio`; `failing_out_stops_after_current_chunk` (FakeSynth call count 1 of 5 sentences); `synth_error_becomes_error_reply`. One `#[ignore]` test `real_voice_speaks_hebrew` using `BlueSynth`.
- [ ] **Step 2: Run** `cargo test -p bluetts-host speak`. Expected: FAIL.
- [ ] **Step 3: Implement.** `BlueSynth` owns `BlueTts`, `Phonemizer`, loaded styles by voice id, and calls `synthesize_text_streaming`. Word events for a sentence are placed with `word_starts` over that sentence's samples, so a sentence is collected before it is sent.
- [ ] **Step 4: Run both**, including `--ignored`. Expected: PASS.
- [ ] **Step 5: Commit** `Speak requests sentence by sentence`.

### Task 7: Helper lifetime

**Files:** Create `crates/host/src/lifetime.rs`.

**Interfaces:**
```rust
pub struct Waits { pub unused: Option<Duration>, pub silent: Option<Duration> }  // None = never
impl Default for Waits  // 120 s, 600 s
pub struct Lifetime;
impl Lifetime {
  pub fn new(waits: Waits, now: Instant) -> Self;
  pub fn connected(&mut self, now: Instant); pub fn disconnected(&mut self, now: Instant);
  pub fn busy(&mut self); pub fn idle(&mut self, now: Instant);   // speech, window, jobs
  pub fn should_exit(&self, now: Instant) -> bool;
}
```

- [ ] **Step 1: Write failing tests:** nothing ever connected → exits at 120 s, not at 119; connected and silent → not at 599 s, exits at 600; busy → never; last disconnect restarts the 120 s; two connected, one leaves → the silent rule applies; `None` waits → never.
- [ ] **Step 2: Run** `cargo test -p bluetts-host lifetime`. Expected: FAIL.
- [ ] **Step 3: Implement** (`busy`/`idle` count, so they nest).
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `Add helper exit rules`.

### Task 8: Pipe server

**Files:** Create `crates/host/src/server.rs`; modify `main.rs`; test `crates/host/tests/server.rs`.

**Interfaces:**
- Consumes: `speak`, `Lifetime`, `protocol`.
- Produces: `pub fn serve(name: &str, synth: Arc<Mutex<dyn Synth>>, waits: Waits) -> anyhow::Result<()>` (returns when it should exit); `bluetts-host.exe` with no arguments serves; a named mutex `Local\BlueTTS-host` keeps one instance.

- [ ] **Step 1: Write failing tests** (FakeSynth, unique pipe name): `hello_then_speak_returns_audio_and_done`; `wrong_version_gets_error`; `two_clients_interleave_and_get_their_own_audio` (different voices and texts); `dropping_a_client_mid_speech_frees_the_engine` (second client gets its first audio within one sentence's time); `exits_after_wait_with_no_clients` (waits of 200 ms); `models_missing_replies_error` (synth that fails to load).
- [ ] **Step 2: Run** `cargo test -p bluetts-host --test server`. Expected: FAIL.
- [ ] **Step 3: Implement.** `CreateNamedPipeW`, byte mode, one thread per client; security descriptor granting only the current user, with a medium integrity label so ordinary programs reach a helper started elevated. On exit, close the listening pipe before anything else. Models load on a background thread at start; `Speak` waits for it. Without a console, log to `home\log.txt`.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `Serve speech over a per-user pipe and exit when unused`.

### Task 9: SAPI engine

**Files:** Create `crates/sapi-dll/src/{engine.rs,client.rs}`; modify `com.rs`, `lib.rs`.

**Interfaces:**
```rust
pub struct Client;
impl Client {
  pub fn connect(voice_id: &str) -> io::Result<Client>;   // starts bluetts-host.exe beside the DLL (or BLUETTS_HOST), retries for 10 s
  pub fn speak(&mut self, req: &SpeakRequest, site: &dyn Site) -> io::Result<()>;
}
pub trait Site { fn aborted(&self) -> bool; fn write(&self, pcm: &[u8]) -> io::Result<()>;
                 fn event(&self, reply: &Reply); }
```
`speak` polls with `PeekNamedPipe` so it sees an abort while waiting; on abort it closes the pipe and returns `Ok`. With no reply for 60 s it returns `TimedOut`. A broken connection before the first reply is retried once against a new helper.

- [ ] **Step 1: Write failing tests** for `Client` against a fake pipe server in the test: `audio_reaches_site_in_order`; `abort_returns_within_200ms_of_a_silent_server`; `server_dying_mid_reply_is_an_error`; `no_helper_and_no_exe_fails_within_11s`.
- [ ] **Step 2: Run** `cargo test -p bluetts-sapi`. Expected: FAIL.
- [ ] **Step 3: Implement `Client`, then `engine.rs`.** `SetObjectToken` keeps an AddRef'd token, takes the voice id from the last part of `GetId`, and connects on a background thread (this preloads). `Speak` turns `SPVTEXTFRAG`s into `Fragment`s (actions Speak, SpellOut and Pronounce → Text; Silence; Bookmark), takes rate and volume from the site, and maps replies to `Write` and `AddEvents` (word boundary 5, bookmark 4 with `wParam` = the number in the name). Failures return `E_FAIL`.
- [ ] **Step 4: Run tests; build both targets.** Expected: PASS.
- [ ] **Step 5: Commit** `Add the SAPI engine over the pipe client`.

### Task 10: End to end

**Files:** Modify `scripts/sapi-test.ps1`, `README.md` (create).

- [ ] **Step 1: Add actions** `Speak` (Noa and Adam to WAV files, Hebrew and English; each WAV over 1 s and not silent), `Events` (word positions match the input; a `<bookmark mark="7"/>` arrives as 7), `Cancel` (async speak of 20 sentences, purge after 1 s, next speak finishes within 10 s), `TwoVoices` (two processes at once).
- [ ] **Step 2: Run all actions** in 64-bit and 32-bit PowerShell with `BLUETTS_HOME` pointing at `dev`. Expected: all PASS.
- [ ] **Step 3: Check the exit rule:** 130 s after the shells close, `Get-Process bluetts-host` finds nothing; record load time and memory with the Hebrew model in `README.md`.
- [ ] **Step 4: Ask the user to try** Balabolka and NVDA, and listen.
- [ ] **Step 5: Commit** `Check the voice end to end`.
