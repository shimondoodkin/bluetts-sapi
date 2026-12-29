# Installing on a computer without internet

1. On a computer with internet, download from the
   [latest release](https://github.com/shimondoodkin/light-blue-tts-sapi/releases/latest):

   | File | Needed |
   |---|---|
   | `BlueTTS-App-Offline.exe` | always |
   | `BlueTTS-Models.exe` | always |
   | `BlueTTS-Models-VoiceMaking.exe` | to add your own voice |
   | `BlueTTS-Models-FullSize.exe` | to run on a graphics card |
   | `BlueTTS-Runtime-OpenVINO.exe` | Intel graphics (with the full-size model) |
   | `BlueTTS-Runtime-CUDA.exe` | NVIDIA cards (with the full-size model) |

2. Carry them over on a USB drive or a network share.
3. Run the program's installer first, then the others you brought.

Nothing needs the internet after that.

## Also carry, if the computer lacks them

- **Microsoft Edge WebView2** (the settings window). Windows 11 has it. Otherwise
  take the "Evergreen Standalone Installer" from Microsoft's WebView2 page.
- **For CUDA:** NVIDIA's CUDA Toolkit 12 and cuDNN 9 for CUDA 12.

## Administrator

Everything installs into your own folders. Windows lets only an administrator
add voices to the list programs see, so the program's installer asks for one
once. Without it the settings window still works, but programs do not offer the
voices.
