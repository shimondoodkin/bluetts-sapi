"""Builds every installer on a Windows build machine, after `cargo build --release`
of the helper and of both voice DLLs.

    python installer/build.py --version 2.0.0 --tag v2.0.0 [--prepare-only]

Downloads ONNX Runtime from its publishers (NuGet, GitHub) and the models from
their authors on Hugging Face (installer/models.json), then runs Inno Setup.
--prepare-only stops before that and needs neither the builds nor Inno Setup.
"""

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import urllib.request
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / "target" / "installer"
OUT = WORK / "out"

NUGET = "https://api.nuget.org/v3-flatcontainer/{0}/{1}/{0}.{1}.nupkg"
ORT_DIRECTML = NUGET.format("microsoft.ml.onnxruntime.directml", "1.24.3")
DIRECTML = NUGET.format("microsoft.ai.directml", "1.15.4")
ORT_OPENVINO = NUGET.format("intel.ml.onnxruntime.openvino", "1.24.1")
ORT_CUDA = "https://github.com/microsoft/onnxruntime/releases/download/v1.23.2/onnxruntime-win-x64-gpu-1.23.2.zip"

CUDA_DLLS = ("onnxruntime.dll", "onnxruntime_providers_cuda.dll", "onnxruntime_providers_shared.dll")


def download(url: str, target: Path) -> Path:
    if not target.exists():
        print(f"downloading {url}", flush=True)
        target.parent.mkdir(parents=True, exist_ok=True)
        part = target.with_name(target.name + ".part")
        with urllib.request.urlopen(url) as answer, part.open("wb") as file:
            shutil.copyfileobj(answer, file, 1 << 20)
        part.replace(target)
    return target


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as file:
        for block in iter(lambda: file.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def unpack(url: str, wanted: dict[str, Path]) -> None:
    """Takes from a zip the member ending in each key."""
    archive = download(url, WORK / "cache" / url.rsplit("/", 1)[1])
    with zipfile.ZipFile(archive) as package:
        for ending, target in wanted.items():
            found = [n for n in package.namelist() if n.endswith(ending)]
            if len(found) != 1:
                sys.exit(f"{archive.name}: {len(found)} files end in {ending}")
            target.parent.mkdir(parents=True, exist_ok=True)
            with package.open(found[0]) as source, target.open("wb") as file:
                shutil.copyfileobj(source, file)


def openvino_runtime(folder: Path) -> None:
    archive = download(ORT_OPENVINO, WORK / "cache" / ORT_OPENVINO.rsplit("/", 1)[1])
    folder.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(archive) as package:
        for name in package.namelist():
            if name.startswith("runtimes/win-x64/native/") and name.endswith(".dll") and not name.endswith("_debug.dll"):
                (folder / name.rsplit("/", 1)[1]).write_bytes(package.read(name))
    if not (folder / "onnxruntime.dll").is_file():
        sys.exit("no onnxruntime.dll in the OpenVINO package")


def program(folder: Path) -> None:
    """The installed layout: helper and ONNX Runtime, one DLL folder per bitness."""
    unpack(ORT_DIRECTML, {
        "runtimes/win-x64/native/onnxruntime.dll": folder / "onnxruntime.dll",
        "runtimes/win-x64/native/onnxruntime_providers_shared.dll": folder / "onnxruntime_providers_shared.dll",
    })
    unpack(DIRECTML, {"bin/x64-win/DirectML.dll": folder / "DirectML.dll"})
    shutil.copy2(ROOT / "LICENSE", folder / "LICENSE.txt")


def builds(folder: Path) -> None:
    for built, target in (
        ("release/bluetts-sapi-host.exe", "bluetts-sapi-host.exe"),
        ("x86_64-pc-windows-msvc/release/bluetts_sapi.dll", "x64/bluetts_sapi.dll"),
        ("i686-pc-windows-msvc/release/bluetts_sapi.dll", "x86/bluetts_sapi.dll"),
    ):
        (folder / target).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(ROOT / "target" / built, folder / target)
    # ONNX Runtime needs Microsoft's C++ runtime, which not every computer has.
    studio = Path(os.environ["ProgramFiles"]) / "Microsoft Visual Studio"
    crt = sorted(studio.glob("*/*/VC/Redist/MSVC/*/x64/Microsoft.VC*.CRT"))
    if not crt:
        sys.exit("no Visual C++ redistributable folder found")
    for dll in crt[-1].glob("*.dll"):
        shutil.copy2(dll, folder / dll.name)


def file_lines(files: list[tuple[Path, str]]) -> str:
    return "".join(
        f'Source: "{source}"; DestDir: "{{app}}{chr(92) + sub if sub else ""}"; Flags: ignoreversion\n'
        for source, sub in files
    )


def write_lists(manifest: dict, models: Path, runtimes: Path) -> dict[str, Path]:
    """The Inno Setup include files, by KIND."""
    lists = {}
    calls = "".join(
        f"  AddModel('{f['path']}', '{f['url']}', '{f['sha256']}', {f['size']}, '{f['set']}');\n" for f in manifest["files"]
    )
    lists["setup"] = WORK / "models.pas.inc"
    lists["setup"].write_text(f"procedure AddModels;\nbegin\n{calls}end;\n", encoding="utf-8")
    for part in ("basic", "full", "voice"):
        chosen = [
            (models / f["path"], str(Path(f["path"]).parent).replace("/", "\\").strip("."))
            for f in manifest["files"] if f["set"] == part
        ]
        lists[part] = WORK / f"{part}.iss.inc"
        lists[part].write_text(file_lines(chosen), encoding="utf-8")
    for name in ("cuda", "openvino"):
        lists[name] = WORK / f"{name}.iss.inc"
        lists[name].write_text(file_lines([(p, "") for p in sorted((runtimes / name).glob("*.dll"))]), encoding="utf-8")
    return lists


def main() -> None:
    arguments = argparse.ArgumentParser()
    arguments.add_argument("--version", required=True)
    arguments.add_argument("--tag", required=True)
    arguments.add_argument("--prepare-only", action="store_true")
    options = arguments.parse_args()

    manifest = json.loads((ROOT / "installer" / "models.json").read_text(encoding="utf-8"))
    bin_folder, models, runtimes = WORK / "bin", WORK / "models", WORK / "runtimes"
    # A build machine keeps target/ between runs, and whatever is here is packed.
    shutil.rmtree(bin_folder, ignore_errors=True)
    program(bin_folder)
    unpack(ORT_CUDA, {f"lib/{dll}": runtimes / "cuda" / dll for dll in CUDA_DLLS})
    openvino_runtime(runtimes / "openvino")
    for entry in manifest["files"]:
        path = download(entry["url"], models / entry["path"])
        if sha256(path) != entry["sha256"]:
            sys.exit(f"hash mismatch: {entry['path']}")
    lists = write_lists(manifest, models, runtimes)
    if options.prepare_only:
        print(f"prepared in {WORK}")
        return

    builds(bin_folder)
    iscc = shutil.which("iscc") or rf"{os.environ['ProgramFiles(x86)']}\Inno Setup 6\ISCC.exe"
    defines = {
        "VERSION": options.version,
        "TAG": options.tag,
        "OUT": OUT,
        "BIN": bin_folder,
        "ICON": ROOT / "crates" / "host" / "icons" / "icon.ico",
    }
    for part in ("basic", "full", "voice"):
        size = sum(f["size"] for f in manifest["files"] if f["set"] == part)
        defines[f"{part.upper()}_MB"] = round(size / 2**20)

    def compile_(kind: str) -> None:
        include = {"setup": "MODEL_LIST"}.get(kind, "MODEL_OR_RUNTIME_FILES")
        extra = {include: lists[kind]} if kind in lists else {}
        command = [iscc, "/Qp", f"/DKIND={kind}"]
        command += [f"/D{name}={value}" for name, value in (defines | extra).items()]
        subprocess.run([*command, str(ROOT / "installer" / "bluetts.iss")], check=True)

    for kind in ("app", "basic", "full", "voice", "cuda", "openvino"):
        compile_(kind)
    # The online setup checks the runtimes it downloads against these very builds.
    for name, file in (("CUDA", "BlueTTS-SAPI-Runtime-CUDA.exe"), ("OPENVINO", "BlueTTS-SAPI-Runtime-OpenVINO.exe")):
        defines[f"{name}_SHA"] = sha256(OUT / file)
        defines[f"{name}_SIZE"] = (OUT / file).stat().st_size
    compile_("setup")
    for path in sorted(OUT.glob("*.exe")):
        print(f"{path.name}: {path.stat().st_size / 2**20:,.0f} MB")


if __name__ == "__main__":
    main()
