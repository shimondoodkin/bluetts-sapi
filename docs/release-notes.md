## BlueTTS SAPI for Windows

For the earlier Hebrew-only engine, take v1.2.0.

Hebrew, English, German, Spanish, Italian and Russian voices for any Windows
program that reads text aloud. Unsigned: Windows SmartScreen may ask you to
choose **More info**, then **Run anyway**.

**With internet:** run `BlueTTS-SAPI-Setup.exe` and tick what you want. It shows what
your computer can use and downloads it.

**To try it:** tick **Thorium Reader** in the setup. It is a free e-book reader by
[EDRLab](https://thorium.edrlab.org/) that reads aloud and highlights each word.

**Without internet:** see [the offline guide](https://github.com/shimondoodkin/bluetts-sapi/blob/bluetts/docs/offline-install.md).

| File | What it is |
|---|---|
| `BlueTTS-SAPI-Setup.exe` | the setup that downloads what you tick |
| `BlueTTS-SAPI-App-Offline.exe` | the program |
| `BlueTTS-SAPI-Models.exe` | the voices and speech models |
| `BlueTTS-SAPI-Models-VoiceMaking.exe` | for adding your own voice |
| `BlueTTS-SAPI-Models-FullSize.exe` | for running on a graphics card |
| `BlueTTS-SAPI-Runtime-OpenVINO.exe` | faster on Intel graphics |
| `BlueTTS-SAPI-Runtime-CUDA.exe` | fastest on NVIDIA (also needs CUDA 12 and cuDNN 9) |

Making the voices appear in programs needs an administrator once.

The models and voices come from their authors and keep their own licences; see
[the README](https://github.com/shimondoodkin/bluetts-sapi/blob/bluetts/README.md#the-models).
