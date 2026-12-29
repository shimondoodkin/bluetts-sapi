## BlueTTS for Windows (SAPI 5)

**Test release:** the installers have not been tried yet. For the finished old
engine, take v1.2.0.

Hebrew, English, German, Spanish, Italian and Russian voices for any Windows
program that reads text aloud. Unsigned: Windows SmartScreen may ask you to
choose **More info**, then **Run anyway**.

**With internet:** run `BlueTTS-Setup.exe` and tick what you want. It shows what
your computer can use and downloads it.

**Without internet:** see [the offline guide](https://github.com/shimondoodkin/light-blue-tts-sapi/blob/bluetts/docs/offline-install.md).

| File | What it is |
|---|---|
| `BlueTTS-Setup.exe` | the setup that downloads what you tick |
| `BlueTTS-App-Offline.exe` | the program |
| `BlueTTS-Models.exe` | the voices and speech models |
| `BlueTTS-Models-VoiceMaking.exe` | for adding your own voice |
| `BlueTTS-Models-FullSize.exe` | for running on a graphics card |
| `BlueTTS-Runtime-OpenVINO.exe` | faster on Intel graphics |
| `BlueTTS-Runtime-CUDA.exe` | fastest on NVIDIA (also needs CUDA 12 and cuDNN 9) |

Making the voices appear in programs needs an administrator once.

The models and voices come from their authors and keep their own licences; see
[the README](https://github.com/shimondoodkin/light-blue-tts-sapi/blob/bluetts/README.md#the-models).
