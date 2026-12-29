"""Assembles our Hugging Face model repository and, with --upload, publishes it.

The files are unchanged copies of the verified ones in dev/models (run
scripts/dev-models.ps1 first). After an upload, installer/models.json records
the revision and every file's size and SHA-256; the installers are built from it.
The owner logs in with `hf auth login`; no token is read or stored here.
"""

import hashlib
import json
import os
import shutil
import sys
import urllib.request
from pathlib import Path

REPO_ID = "shimondoodkin/bluetts-sapi-models"
UPSTREAM = "https://huggingface.co/notmax123/BlueV3-onnx/resolve/d0a0270e60b96d5066cfe7ebed1f7c2872361c43"
LICENCE_FILES = {
    "LICENSES.md": "LICENSES.md",
    "LICENSE.OpenRAIL-M": "LICENSE.OpenRAIL-M",
    "frontend/renikud/LICENSE": "LICENSE.renikud-plus",
}
# What an installer offers separately; every other file is the basic set.
SETS = {"vector_estimator.onnx": "full", "reference_encoder.onnx": "voice"}

ROOT = Path(__file__).resolve().parent.parent
MODELS = ROOT / "dev" / "models"
OUT = ROOT / "dev" / "model-repo"

CARD = """---
license: other
license_name: see-licenses-md
license_link: https://huggingface.co/shimondoodkin/bluetts-sapi-models/blob/main/LICENSES.md
pipeline_tag: text-to-speech
language: [he, en, de, es, it, ru]
tags: [onnx, text-to-speech, sapi, windows]
---

# Models for BlueTTS on Windows (SAPI 5)

The files [the Windows voice engine](https://github.com/shimondoodkin/light-blue-tts-sapi/tree/bluetts)
loads, in the layout it reads. They are **unchanged copies** of:

- [notmax123/BlueV3-onnx](https://huggingface.co/notmax123/BlueV3-onnx) (BlueTTS by Maxim Melichov
  and contributors): speech models, voices and word lists
- [notmax123/RenikudPlus](https://huggingface.co/notmax123/RenikudPlus) at `679c56c`: Hebrew
  pronunciation (`renikud-plus.onnx` is its int8 file)

## Licences

Each file keeps its own licence; [LICENSES.md](LICENSES.md) is upstream's list (its paths are
those of the upstream bundle). Note in particular:

- `vocoder.onnx` is under the [BigScience OpenRAIL-M](LICENSE.OpenRAIL-M) licence. **Its use
  restrictions (Attachment A) apply to you** and to anyone you pass it on to.
- `polyg2p/de.lex` and `polyg2p/it.lex` are derived from Wiktionary, **CC BY-SA**; see
  [polyg2p/NOTICE](polyg2p/NOTICE).
- The 15 voices come from LibriTTS-R speakers, CC BY 4.0.
- RenikudPlus is Apache-2.0.

Use only voices you have permission to copy.

## Files

| File | Needed for |
|---|---|
| everything not listed below | the voices |
| `vector_estimator.onnx` | graphics-card and full-size run modes |
| `reference_encoder.onnx` | adding your own voice |
"""


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as file:
        for block in iter(lambda: file.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def assemble() -> list[dict]:
    if not (MODELS / "vocoder.onnx").is_file():
        sys.exit(f"no models in {MODELS}; run scripts/dev-models.ps1 first")
    if OUT.exists():
        shutil.rmtree(OUT)
    for source in sorted(p for p in MODELS.rglob("*") if p.is_file()):
        target = OUT / source.relative_to(MODELS)
        target.parent.mkdir(parents=True, exist_ok=True)
        try:
            os.link(source, target)  # no second copy on disk
        except OSError:
            shutil.copy2(source, target)
    for name, local in LICENCE_FILES.items():
        with urllib.request.urlopen(f"{UPSTREAM}/{name}") as answer:
            (OUT / local).write_bytes(answer.read())
    (OUT / "README.md").write_text(CARD, encoding="utf-8", newline="\n")
    return [
        {
            "path": (name := p.relative_to(OUT).as_posix()),
            "size": p.stat().st_size,
            "sha256": sha256(p),
            "set": SETS.get(name, "basic"),
        }
        for p in sorted(OUT.rglob("*"))
        if p.is_file() and p.name != "README.md"
    ]


def main() -> None:
    files = assemble()
    for name in SETS:
        if not any(f["path"] == name for f in files):
            sys.exit(f"missing {name}")
    for part in ("basic", "full", "voice"):
        chosen = [f for f in files if f["set"] == part]
        print(f"{part}: {len(chosen)} files, {sum(f['size'] for f in chosen) / 2**20:,.0f} MB")
    if "--upload" not in sys.argv:
        print(f"assembled in {OUT}; --upload publishes it to {REPO_ID}")
        return
    from huggingface_hub import HfApi

    api = HfApi()
    api.create_repo(REPO_ID, repo_type="model", private=False, exist_ok=True)
    commit = api.upload_folder(repo_id=REPO_ID, folder_path=str(OUT), commit_message="BlueTTS models for Windows")
    manifest = {"repo": REPO_ID, "revision": commit.oid, "files": files}
    (ROOT / "installer").mkdir(exist_ok=True)
    (ROOT / "installer" / "models.json").write_text(json.dumps(manifest, indent=1) + "\n", encoding="utf-8", newline="\n")
    print(f"uploaded {commit.oid}; wrote installer/models.json")


if __name__ == "__main__":
    main()
