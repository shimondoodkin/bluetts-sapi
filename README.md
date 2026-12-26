# Phonikud SAPI - Hebrew Neural TTS for Windows

A native Windows SAPI 5 text-to-speech engine for Hebrew, powered by the [Phonikud TTS](https://github.com/thewh1teagle/phonikud) neural TTS model (Piper VITS).

Registers as a standard Windows voice — works with any SAPI 5 application (Narrator, screen readers, Balabolka, etc.).

## Features

- **SAPI 5 integration** — appears as a standard Windows voice
- **CPU-only** — works out of the box, no GPU required
- **Hebrew diacritization** — automatic nikud via [phonikud-rs](https://github.com/shimondoodkin/phonikud-rs)
- **CLI tool** — `phonikud-tts.exe` for command-line speech synthesis

## Installation

1. Download and run **Phonikud-TTS-SAPI-Setup.exe** (app installer)
2. Download and run **Phonikud-TTS-SAPI-Models.exe** (model files)
3. Done! The voice appears in Windows speech settings.

## Download Models

You can either download a pre-built models ZIP from the [Releases](https://github.com/shimondoodkin/phonikud-tts-sapi/releases) page, or prepare them from scratch:

### Prepare models from scratch

```bash
# 1. Download raw models from HuggingFace
python scripts/download_models.py
```

## Building from Source

### Prerequisites

- Windows 10/11 x64
- [Rust](https://rustup.rs/) (stable, MSVC toolchain)
- [Visual Studio](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with "Desktop development with C++" workload
- [Python 3.x](https://www.python.org/downloads/) (for model scripts)
- [NSIS](https://nsis.sourceforge.io/) (for building installers)

```bash
# Install Rust (if not installed)
winget install Rustlang.Rustup

# Install NSIS (if not installed)
choco install nsis -y
```

### Build

```bash
cargo build --release
```

Build outputs in `target/release/`:
- `phonikud_sapi.dll` — SAPI 5 COM engine
- `phonikud-tts.exe` — CLI tool
- `onnxruntime.dll` — ONNX Runtime (auto-downloaded by build.rs)

### Register the SAPI Voice

```bash
regsvr32 target\release\phonikud_sapi.dll
```

### Deploy to Program Files (development)

PowerShell scripts for deploying built files to the install directory without running the full NSIS installer:

```powershell
# Deploy DLL + ORT + models + register COM (requires admin)
powershell -ExecutionPolicy Bypass -File dev-deploy-sapi.ps1

# Deploy models only (requires admin)
powershell -ExecutionPolicy Bypass -File dev-deploy-models.ps1

# Uninstall (unregister COM + remove install directory)
powershell -ExecutionPolicy Bypass -File dev-uninstall.ps1
```

### Build NSIS Installers

```bash
mkdir target\installer

# App installer
makensis installer\setup.nsi

# Models installer (requires models/ to be populated)
makensis installer\setup-models.nsi
```

## Credits

- **Phonikud TTS** by [thewh1teagle](https://github.com/thewh1teagle/phonikud) — Hebrew text-to-speech ([paper](https://arxiv.org/abs/2506.12311), [demo](https://huggingface.co/spaces/thewh1teagle/phonikud-tts))
- **Phonikud** Hebrew diacritization by [thewh1teagle](https://github.com/thewh1teagle/phonikud) (ONNX: [thewh1teagle/phonikud-onnx](https://huggingface.co/thewh1teagle/phonikud-onnx))
- **ONNX Runtime** by Microsoft
- SAPI 5 engine implementation by Shimon Doodkin

## License

MIT License. See [LICENSE](LICENSE).
