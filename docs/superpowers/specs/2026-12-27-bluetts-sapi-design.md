# BlueTTS for Windows: design

Date: 2026-12-27. Status: waiting for approval.

## Intent

Move the Windows voice from the old LightBlue model to BlueTTS (BlueV3): new text handling,
phonemizer, tokenizer, voice model and voice cloning. Users add voices themselves in a settings
panel instead of getting a fixed list registered at install. The voice must work in any Windows
SAPI 5 program, 32-bit or 64-bit.

Why (assumed): to read with chosen or cloned voices in ordinary Windows reading programs.

## Goals

1. Hebrew, English, German, Spanish, Italian and Russian speech through SAPI 5.
2. Works in 32-bit and 64-bit programs.
3. Models are loaded once and shared by all programs.
4. A panel to add a voice from a recording, preview it, rename, delete, and switch built-in voices
   on or off. Changes show up in programs without an administrator prompt.
5. Speech starts after the first sentence, stops at once when a program cancels, and word
   highlighting and SAPI bookmarks work (screen readers depend on bookmarks).
6. Upstream text and model updates can be pulled without porting them by hand.

## Non-goals

Yiddish, model training and export, Narrator's natural
voices, non-Windows platforms, and an HTTP server.

## Anti-goals

- A broken voice list in other programs (a failing enumerator affects all SAPI voices).
- A copied and drifting fork of upstream's text handling.
- A program that loads gigabytes of models into its own process.

## Constraints and facts

- `blue-rs` (github.com/maxmelichov/MamboTTS, `crates/blue-rs`, MIT) is the author's Rust port:
  text handling, G2P, inference, streaming by chunk, voice cloning from an audio file, optional GPU
  (wgpu: DX12/Vulkan, full-size model only). It reports no word timings. Its README says golden tests check the text
  stages against the Python reference. Not yet built or run here.
- Models: `notmax123/BlueV3-onnx`. MamboTTS's `mambotts-registry` crate lists the files, sizes,
  SHA-256 sums and the on-disk layout `blue-rs` expects (about 740 MB; the reference encoder,
  136 MB, is separate).
- Voices are JSON files tied to one checkpoint (`"model"`). Old LightBlue voices do not work.
- Licences (the bundle's `LICENSES.md`): the audio decoder is an OpenRAIL-M derivative (its use
  restrictions travel with it); German and Italian lexicons are CC BY-SA; the voices are CC BY
  4.0; polyg2p is Apache-2.0. The bundle calls the RenikudPlus weights Apache-2.0 while its code
  repository says CC BY 4.0, so attribute it either way. Shown in the installer and the panel.

## Approaches

| | Approach | Trade-off |
|---|---|---|
| A | Engine inside each program (today's design) | Simple, but each program loads the models; 32-bit programs cannot hold them |
| **B** | **Thin voice DLL (32 and 64-bit) plus one 64-bit helper** | **Chosen.** Shared models, crash isolation; adds a local protocol |
| C | Bundle the Python package as the helper | Least porting, but ships a Python runtime; unneeded since `blue-rs` exists |

For voices: writing registry entries per voice needs an administrator prompt on every change. A
SAPI token enumerator, registered once at install, lists voices from a folder. **Chosen: the
enumerator.** The technique is used by gexgd0419/NaturalVoiceSAPIAdapter (MIT).

## Design

A new repository folder, `bluetts-sapi`. The old `lightblue-sapi` is a source to copy from and is
left unchanged.

```
program (32/64-bit)
  └─ bluetts_sapi.dll  ── named pipe ──▶  bluetts-host.exe (64-bit) ── blue-rs ── models
       enumerator + engine                   └─ tray icon + settings panel
```

### Pieces

| Piece | Job | Depends on |
|---|---|---|
| `protocol` crate | Message types and framing | nothing Windows-specific |
| `voices` crate | Read and write the voice catalog | nothing Windows-specific |
| `sapi-dll` crate (x86, x64) | Token enumerator, `ISpTTSEngine`, pipe client | `protocol`, `voices` |
| `host` crate (x64) | Run workers that load models and speak; clone, download, panel | `protocol`, `voices`, `blue-rs` (git, pinned commit) |
| installers (NSIS) and GitHub Actions | App installer (copies files, registers both DLLs), one installer per extra runtime | the old workflows as a starting point |

The DLL links no ONNX Runtime and loads no model.

### Voice list

- Registered under `HKLM\...\Speech\Voices\TokenEnums` in both the 64-bit and 32-bit views.
- The list is registered in both voice categories, `Speech` and `Speech_OneCore`:
  Chrome and Edge read only the second.
- Each token is a key under `HKCU\Software\BlueTTS\Voices`, mirrored from
  `%LOCALAPPDATA%\BlueTTS\voices.json` (the catalog) each time voices are listed, so programs can
  reopen a saved voice. Listing voices never starts the helper and never returns an error: a bad
  entry is skipped and logged, and a missing catalog gives the two default voices.
- A voice's ID is fixed when it is created; renaming changes only the display name, so programs
  keep their selection.
- Each voice advertises all six languages.

### Run modes

Machines differ, so the user chooses how the models run: one setting for all voices (a per-voice
choice was dropped 2026-12-29 as not needed).

| Mode | Runs on | Extra download |
|---|---|---|
| CPU, int8 (default; ships with the models) | CPU | none |
| CPU, full size | CPU | full-size step model, about 256 MB |
| GPU, DirectML | any DirectX 12 card, chosen from a list: text encoder, step model, vocoder | the same |
| GPU, CUDA | NVIDIA cards: text encoder, step model, vocoder | the same, plus the CUDA runtime installer; the user installs CUDA 12 and cuDNN 9 |
| OpenVINO | Intel CPU, GPU or NPU | the same, plus the OpenVINO runtime installer |
| GPU, author's engine | step model on the GPU (wgpu), the rest on CPU | the same |

- **Test speed** in the panel speaks one sample with every mode, shows the time of each and marks
  the fastest. A mode that fails to start is shown as unavailable, with the reason.
- A mode that fails while speaking falls back to CPU int8, and the panel says so.
- The helper loads a mode's models the first time it is used.
- DirectML needs a small change in `blue-rs` (it runs ONNX models on CPU only): see the fork rule
  below. The ONNX Runtime shipped is the DirectML build, which also runs the CPU modes.
- A process can load only one build of ONNX Runtime, so the helper runs the models in worker
  processes, one per runtime in use. This also keeps a GPU driver crash away from the helper.
- Extra runtimes are separate downloads, as in the old engine's releases: GitHub Actions builds
  `...-ORT-CUDA.exe` and `...-ORT-OpenVINO.exe` and attaches them to the release. The app
  installer carries the DirectML build only.
- Each runtime installs into its own folder (`runtimes\cuda`, `runtimes\openvino`) and no longer
  overwrites the default `onnxruntime.dll`, so several can be installed at once.
  Each worker process loads the runtime of its own folder. If that cannot be made to work,
  falling back to the old way (a runtime installer replaces `onnxruntime.dll`, one extra runtime
  at a time) is acceptable.
- The panel shows which runtimes are installed. For a missing one it links to the download, and
  for CUDA it says which NVIDIA libraries are missing. The same `blue-rs` change covers all of
  them. CUDA was measured 2026-12-29; OpenVINO on Iris Xe too: 0.14 s per audio second
  against 0.21 for the default. Only its graphics device is offered, not its CPU or NPU.

### Speaking

1. The DLL sends text fragments (text, source offset, language id, rate, volume, bookmarks,
   silences) and the voice ID. It starts the helper if it is not running.
2. The helper splits the text into sentences, keeping source offsets, joining fragments under three
   words to a neighbour. It calls `blue-rs` once per sentence.
3. It streams back audio (44.1 kHz, 16-bit mono) and events. Word positions come from the model:
   its attention says which letter each audio frame speaks (`vendor/blue-rs`, a small patch that
   returns it). A written word said as several ("40") takes the time of its first. Where there is
   no attention (the GPU engine), positions are estimated from word lengths. (Changed 2026-12-28:
   the estimate alone was typically 0.3 s off; this is about 0.1 s.)
4. When the program aborts, the DLL closes the request and the helper stops at the next chunk.

Language: a language set by the program (SAPI XML) wins; otherwise Hebrew letters mean Hebrew,
Cyrillic means Russian, and Latin letters use the voice's "Latin text language" (default English).

One sentence is synthesised at a time. When several programs speak, requests take turns sentence
by sentence.

The pipe is per user and open only to that user.

### Helper lifetime

The helper runs only while it is useful.

**Starts** when a program selects a BlueTTS voice (so loading begins before the first sentence),
or when the user opens the app. Listing voices never starts it. There is one helper per user; a
second launch just shows the settings window.

**Stays** while anything is being spoken or is queued, the settings window is open, or a download
or voice cloning is running.

**Exits** (process, workers and tray icon) after the first of these that applies:

| Situation | Wait | Choices |
|---|---|---|
| No program is connected | 2 minutes | 30 s, 2 min, 10 min, never |
| Programs are connected but silent | 10 minutes | 2 min, 10 min, 1 hour, never |

- A program counts as connected while it holds a BlueTTS voice. One that crashes or closes drops
  off by itself. Several programs share the helper and take turns sentence by sentence.
- A program still open after the helper left starts it again on its next sentence; that sentence
  is late by the load time.
- A request that arrives while the helper is exiting is retried against a new one.
- **Keep always running** sets both to never and starts the helper at sign-in (off by default).
  For screen reader users.
- Quit in the tray stops any speech at once; the next request starts the helper again.
- A helper started by a program run as administrator must still accept ordinary programs.

Load time, measured 2026-12-28 with the files already cached: the four speech models take 1.3 s
and about 230 MB. The Hebrew pronunciation model is not included and is expected to add most.

### Settings panel

A Tauri window in the helper (web view, so Hebrew displays right to left correctly).

- **Voices:** the list, with on/off, preview, speed, Latin text language, rename, delete.
- **Add voice:** pick WAV, MP3, FLAC, OGG or M4A (about 10 s; the first 9 s are used), name it,
  preview, save. A note says to use only voices you have permission to copy.
- **Record yourself** (added 2026-12-29): instead of a file, read one of a few short texts aloud.
  The take is cut to the speech, checked for level and length, and can be heard and redone.
- **Run modes:** default mode, GPU choice, Test speed, extra download.
- **Models:** download with progress, resume and checksum; or point at an existing folder.
- **General:** the two waiting times, keep always running, licences.

### Errors

- Models missing: speaking fails with a SAPI error and the tray shows "Download models".
- Helper crash: the current request fails; the next one starts it again.
- A recording under 1 s or unreadable: the panel shows why and saves nothing.

## Two kinds of install

Added 2026-12-29. For the installer plan; not built.

- **For me only (the default):** program and models in the user's folders. **For everyone:** in
  shared system folders.
- Either needs one administrator step at install: SAPI did not list a voice or a voice list
  registered under HKCU (tried 2026-12-29). Adding and changing one's own voices needs none.
- **Many users cannot elevate** (institutional computers), so a no-administrator route must
  exist. Programs' voice menus are then out of reach. A per-user default voice (`DefaultTokenId`
  pointing at an HKCU token) is picked up by new programs (tried 2026-12-29). Candidates, not yet
  chosen: that setting, an NVDA add-on, a read-aloud shortcut in the helper, a browser extension.
- In a system-wide install the window separates the user's voices and settings from the system's;
  a system change asks for elevation. A user install has no system part.
- **A voice a user adds is private.** A **Share** button copies it to the shared folder, after an
  administrator prompt. The window then says it was copied, where to, and that every account on
  the computer can use it; the voice is marked shared, and the shared copy can be removed.

## Our model repository

The model files are large, so they live on Hugging Face: the app downloads them from our own model
repository, not from upstream's. GitHub releases carry no models, and the old models installer
and its workflow are dropped.

- It holds exactly the files the app needs, in the layout `blue-rs` reads, gathered from
  `notmax123/BlueV3-onnx` and `notmax123/RenikudPlus` at the revisions `mambotts-registry` pins.
  Upstream squashes its history, so old revisions can stop resolving.
- It carries every licence file and notice from upstream, and a model card naming the sources and
  revisions.
- A script in our repository builds the folder and uploads it. The app pins a revision and checks
  SHA-256.
- The files start as unchanged copies. Changed models (for example slimmed graphs) are added only
  after they are compared with the originals.
- The owner logs in to Hugging Face on their own machine; the token is never stored in the
  repository.

## Computers without internet

A guide, `docs/offline-install.md`, written last, when the real files and screens exist:

1. On a computer with internet, download the app installer, any runtime installers, and the model
   folder from our Hugging Face repository.
2. Carry them over (USB drive or network share).
3. Run the installers, then in the panel choose **Use an existing folder**. The panel checks every
   file's size and SHA-256 and names anything missing or damaged, without going online.

The guide also lists what else must be carried: the full-size model for the modes that need it,
the reference encoder for voice cloning, the WebView2 offline installer if Windows lacks it, and
CUDA 12 and cuDNN 9 for CUDA. Nothing in the app needs the internet once the files are in place.

## Calls made for you (change any)

- **Programs covered:** ordinary desktop programs of the signed-in user, including ones run as
  administrator. Not Windows services, the sign-in screen or sandboxed apps.
- **Release:** public GitHub releases as before, unsigned, with an uninstaller.
- **Built-in voices:** the bundle's 15 (LibriTTS-R speakers, CC BY 4.0), downloaded with the
  models. Only two are on at first, Noa (female) and Adam (male), on the CPU; the user switches
  others on in the panel. Each speaks all six languages.
- **If `blue-rs` falls short:** fix it in a small fork, pinned, and offer the fix upstream. If it
  cannot build or speak correctly at all, stop and revisit the design. "Upstream" means
  MamboTTS's `blue-rs`; it follows BlueTTS.
- **Speed:** int8 on the CPU is the default. Other run modes are the user's choice (below).
  CUDA and OpenVINO are in the first version, as separate runtime downloads.

## Testing

- Unit tests for `protocol`, `voices`, sentence splitting, offsets and language choice.
- A helper test that runs without SAPI: text in, audio and events out.
- A SAPI test script run by 64-bit and by 32-bit PowerShell: list voices, speak to a WAV, check
  word and bookmark events, cancel.
- By hand: Balabolka, NVDA and Windows speech settings.

## Order of work

1. **First, two checks that could change the design:** `blue-rs` builds on Windows and speaks all
   six languages; a minimal enumerator's voice appears in 32-bit and 64-bit programs, including
   Balabolka. If the enumerator fails there, fall back to registry entries written with an
   administrator prompt.
2. Helper speaking over the pipe.
3. SAPI DLL.
4. Panel and cloning.
5. Model download and installer.
6. GPU run modes (DirectML, CUDA, OpenVINO, the author's engine), the runtime installers and
   their workflows, and the speed test.
7. The offline install guide, tried on a computer with its network off.

## Left to the builder

Message encoding, the exact catalog format, panel layout, and logging.
