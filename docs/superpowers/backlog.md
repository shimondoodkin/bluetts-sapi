# Backlog

Left over from plan 1 (voice that speaks), for later.

0 matches for 'minor (deferred)'
- Setting for extra time between words, in percent, rendered by the model (pause symbols / longer duration), not by cutting audio. The user asked for this after everything else works.
- The GPU engine gives no attention, so word highlighting there falls back to an estimate.

- Run modes: downloadable runtime packs built by GitHub Actions (CUDA, OpenVINO).
- OpenVINO on the processor is not offered. Measured 0.17 s per audio second against 0.21 for the
  default, but its audio differs from the ordinary CPU run (4.2 dB apart) even with
  `precision=ACCURACY`, and why is not known.
- Run modes, minor findings left from review:
  - `directml:<index>` can mean another card after docking or a display change; store the card's name too.
  - Test speed does not notice a sentence or a model load already under way when it starts.
  - An unreadable line is slow in a non-default mode (the CPU model is loaded to try it).
  - A very long, slow piece could pass the worker's size or time limit.
  - After a one-off failure the CPU is used until the choice changes; add "Try again".
- Installers (built 2026-12-29) install for the current user only. The system-wide install with
  User and System tabs is not built.
- Security: the voice DLL is registered machine-wide but sits in a user-writable folder, so
  another program of the same user could replace it and have it loaded by an elevated program.
  Installing the program under Program Files would close that (needs the administrator the
  registration already asks for).
- Choosing which languages' models to download: the Hebrew pronunciation model (297 MB) is
  always taken.
