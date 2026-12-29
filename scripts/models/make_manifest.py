"""Writes installer/models.json: for every model file the program loads, where
its original is upstream (at a pinned revision), its size and its SHA-256.

The files are used unchanged, so there is no copy of them to keep: the
installers download the originals. Run scripts/dev-models.ps1 first; a file
in dev/models that is not byte for byte an upstream one stops this.
"""

import hashlib
import json
import sys
import urllib.request
from pathlib import Path

BLUE = ("notmax123/BlueV3-onnx", "d0a0270e60b96d5066cfe7ebed1f7c2872361c43")
SOURCES = (
    BLUE,
    # The int8 step model is only in this revision.
    ("notmax123/BlueV3-onnx", "f0db5595f83dc3df0e46eb6d74f083a2b5ccd74d"),
    ("notmax123/RenikudPlus", "679c56ca449d41873fb8ff7711ddf7563d28198f"),
)
# Installed with the models: upstream's path, and the name it gets.
LICENCE_FILES = {
    "LICENSES.md": "LICENSES.md",
    "LICENSE.OpenRAIL-M": "LICENSE.OpenRAIL-M",
    "frontend/renikud/LICENSE": "LICENSE.renikud-plus",
}
# What an installer offers separately; every other file is the basic set.
SETS = {"vector_estimator.onnx": "full", "reference_encoder.onnx": "voice"}

ROOT = Path(__file__).resolve().parents[2]
MODELS = ROOT / "dev" / "models"


def address(repo: str, revision: str, path: str) -> str:
    return f"https://huggingface.co/{repo}/resolve/{revision}/{path}"


def upstream() -> dict[str, str]:
    """Checksum to address: SHA-256 of large files, git's blob id of small ones."""
    found = {}
    for repo, revision in SOURCES:
        url = f"https://huggingface.co/api/models/{repo}/tree/{revision}?recursive=true&limit=1000"
        with urllib.request.urlopen(url) as answer:
            for f in json.load(answer):
                if f["type"] == "file":
                    checksum = f["lfs"]["oid"] if "lfs" in f else f["oid"]
                    found.setdefault(checksum, address(repo, revision, f["path"]))
    return found


def entry(name: str, data: bytes, url: str) -> dict:
    return {
        "path": name,
        "size": len(data),
        "sha256": hashlib.sha256(data).hexdigest(),
        "set": SETS.get(name, "basic"),
        "url": url,
    }


def main() -> None:
    if not (MODELS / "vocoder.onnx").is_file():
        sys.exit(f"no models in {MODELS}; run scripts/dev-models.ps1 first")
    originals = upstream()
    files = []
    for path in sorted(p for p in MODELS.rglob("*") if p.is_file()):
        name = path.relative_to(MODELS).as_posix()
        data = path.read_bytes()
        blob = hashlib.sha1(b"blob %d\0" % len(data) + data).hexdigest()
        url = originals.get(hashlib.sha256(data).hexdigest()) or originals.get(blob)
        if not url:
            sys.exit(f"{name} is not an upstream file")
        files.append(entry(name, data, url))
    for source, name in LICENCE_FILES.items():
        url = address(*BLUE, source)
        with urllib.request.urlopen(url) as answer:
            files.append(entry(name, answer.read(), url))
    files.sort(key=lambda f: f["path"])
    for name in SETS:
        if not any(f["path"] == name for f in files):
            sys.exit(f"missing {name}")
    (ROOT / "installer" / "models.json").write_text(json.dumps({"files": files}, indent=1) + "\n", encoding="utf-8", newline="\n")
    for part in ("basic", "full", "voice"):
        chosen = [f for f in files if f["set"] == part]
        print(f"{part}: {len(chosen)} files, {sum(f['size'] for f in chosen) / 2**20:,.0f} MB")


if __name__ == "__main__":
    main()
