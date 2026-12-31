# BlueTTS SAPI for Windows

The six-language BlueTTS voices in any Windows program that uses SAPI 5, 32-bit
or 64-bit. In progress: the voices speak, the settings window works and they can run
on the CPU or a graphics card; installers are built by GitHub Actions (see
[the offline guide](docs/offline-install.md) and `installer/`).

## Try it with Thorium Reader

[Thorium Reader](https://thorium.edrlab.org/) is a free e-book reader by EDRLab
that reads books aloud and highlights each word as it is spoken. It is a good way
to hear these voices: tick **Thorium Reader** in the setup, or install it
yourself. Then open a book, start reading aloud, and pick a voice named
`BlueTTS …` for the book's language. Restart Thorium if it was open during the
install.

## Parts

| Folder | What it is |
|---|---|
| `crates/sapi-dll` | what programs load: the voice list and the SAPI engine |
| `crates/host` | `bluetts-sapi-host.exe`, which loads the models once and speaks for every program |
| `crates/protocol`, `crates/voices` | the pipe between them, and the voice catalog |

The helper starts when a program selects a voice and leaves 2 minutes after the
last program disconnects, or after 10 minutes of silence (both can be changed).

## Settings and your own voices

Click the BlueTTS icon by the clock, or run the helper with `--settings`:

```powershell
.\dev\bin\bluetts-sapi-host.exe --settings
```

**Voices** switches the 15 built-in voices on or off and sets each one's name,
speed and the language of Latin-script text. **Add voice** makes a voice from a
recording of about ten seconds (WAV, MP3, FLAC, OGG or M4A); use only voices you
have permission to copy. Changes reach programs the next time they list voices,
with no administrator prompt.

For a voice that sounds like you: record at least 6 seconds (up to 9), in a room
without echo (soft furnishings, or a parked car), with little noise, close to the
microphone; a wired headset microphone beats a laptop's own or a Bluetooth one.
The voice's sound and pitch are copied; a smile, speed and emphasis mostly not.

## How voices run

**General** chooses one way for all voices. **Test speed** times each way this
computer can use and marks the fastest; close busy programs first.

| Way | Needs |
|---|---|
| CPU, small model (default) | nothing more |
| CPU, full-size model | the full-size model file |
| A graphics card through DirectX | the full-size model |
| NVIDIA CUDA | the full-size model, ONNX Runtime 1.23.2 CUDA in `runtimes\cuda`, CUDA 12 and cuDNN 9 |
| The model author's graphics engine | the full-size model; highlighting follows words only roughly |

Intel graphics can also run through OpenVINO. The first time it takes about a
minute to get ready; a program that asks for speech during that minute may give
up once. If the chosen way cannot run, or
fails while speaking, the voices speak on the CPU and General says why. Every way
but the default runs in a second process of the helper.

## Build and try

Needs the folders `MamboTTS`, `bluetts-models` and `phonikud-tts-sapi` (for ONNX
Runtime) beside this one.

```powershell
pwsh -File scripts\dev-models.ps1
```
```powershell
pwsh -File scripts\dev-runtimes.ps1
```
```powershell
cargo build --release -p bluetts-host
```
```powershell
foreach ($t in 'x86_64','i686') { cargo build --release -p bluetts-sapi --example probe --target "$t-pc-windows-msvc"; cargo build --release -p bluetts-sapi --target "$t-pc-windows-msvc" }
```

Test through SAPI without an administrator (registers for your user during the
test only), in 64-bit and then 32-bit PowerShell:

```powershell
pwsh -File scripts\stage.ps1; pwsh -File scripts\sapi-test.ps1 -Action All -Local
```
```powershell
C:\Windows\SysWOW64\WindowsPowerShell\v1.0\powershell.exe -ExecutionPolicy Bypass -File scripts\sapi-test.ps1 -Action All -Local
```

Make the voices appear in programs (administrator):

```powershell
pwsh -File scripts\register.ps1
```

Rust tests: `cargo test --release` (set `BLUETTS_SAPI_ORT_DLL` to an
`onnxruntime.dll`); `-- --include-ignored` adds the ones that need the models.

Logs: `%LOCALAPPDATA%\BlueTTS-SAPI\log.txt`.

## Measured

On an 8-thread laptop CPU, int8 step model: the helper loads all models,
including the Hebrew one, in about 3.4 s (files already cached) and then holds
about 600 MB.

Seconds of work per second of speech (less is faster), i7-1165G7 with a GTX 1650
Ti, idle and plugged in, median of 5: CPU small 0.21, CPU full-size 0.29, Iris Xe
DirectX 0.32, GTX DirectX 0.22, CUDA 0.06, author's engine 0.09. Iris Xe OpenVINO, measured later over
3 rounds, 0.14 (CPU small 0.21 in the same rounds). A busy computer
can double or triple them.

## The models

Used unchanged, from [notmax123/BlueV3-onnx](https://huggingface.co/notmax123/BlueV3-onnx)
and [notmax123/RenikudPlus](https://huggingface.co/notmax123/RenikudPlus): nothing is
retrained, converted or regenerated, and there is no copy of them to keep.
`installer/models.json` pins each file's address, size and SHA-256
(`scripts/models/make_manifest.py` writes it). The int8 step model and int8 Hebrew
pronunciation model are upstream's own exports; upstream says its int8 Hebrew one
reads 1 to 2% of words differently from the full one.

The one change is made in memory when the step model is loaded: two attention
layers are added to its outputs, so that words can be highlighted
(`vendor/blue-rs/src/align.rs`; `scripts/models/add_attention_outputs.py` writes the
same thing to a file). No weight changes.

`vocoder.onnx` is under the BigScience OpenRAIL-M licence, whose use restrictions
apply to whoever uses it; `LICENSES.md`, installed with the models, lists the rest.
