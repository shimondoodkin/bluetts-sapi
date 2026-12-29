# blue-rs, patched

Copied from `crates/blue-rs` of https://github.com/maxmelichov/MamboTTS
at `4cb4d479065241df852f7f6439b9855ece77dc9e` (MIT, see LICENSE). Tests, examples and
their data are left out; `bluetts-engine` and `renikud-plus-rs` come from the
same repository and revision.

One change, for word highlighting: the step model is loaded with its attention
layers as extra outputs, and `ChunkInfo::alignment` carries what they showed on
the last step. Without it (another model, or the GPU engine) it is `None`.
The change is in `src/lib.rs` and `src/align.rs`. When updating the copy,
reapply those two.

- `src/lib.rs`, `Cargo.toml`: `Provider` and `BlueTts::from_dir_on` run the text encoder, step
  model and vocoder on a graphics card (DirectML, CUDA or OpenVINO on Intel graphics).
- `src/clone.rs`: `decode_audio_start` decodes only the first seconds of a recording; the
  unreadable-audio message does not name MamboTTS.
