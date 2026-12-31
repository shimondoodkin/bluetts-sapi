"""Runs the built setup for real, on a throwaway build machine only: it installs
BlueTTS SAPI, downloads the models from their authors and Thorium Reader from
its own, checks them, and uninstalls.

    python installer/test_setup.py target/installer/out

A part of one model is left behind first, as a cut-off run would leave it, so
the setup also has to carry on a download from the real server.
"""
import hashlib
import json
import os
import subprocess
import sys
import urllib.request
import winreg
from pathlib import Path

HERE = Path(__file__).resolve().parent


def sha256(path: Path) -> str:
    with open(path, "rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def registered() -> str | None:
    try:
        key = r"SOFTWARE\Classes\CLSID\{C8711049-BCA1-47EB-BFA0-A5D626E74FED}\InprocServer32"
        return winreg.QueryValue(winreg.HKEY_LOCAL_MACHINE, key)
    except OSError:
        return None


def main() -> None:
    if not os.environ.get("CI"):
        sys.exit("this installs BlueTTS over yours; it runs only where CI is set")
    out = Path(sys.argv[1]).resolve()
    manifest = json.loads((HERE / "models.json").read_text(encoding="utf-8"))
    basic = [f for f in manifest["files"] if f["set"] == "basic"]
    local = Path(os.environ["LOCALAPPDATA"])
    data, app = local / "BlueTTS", local / "Programs" / "BlueTTS"

    # A half-arrived copy of the largest file.
    largest = max(basic, key=lambda f: f["size"])
    (data / "downloads").mkdir(parents=True, exist_ok=True)
    half = largest["size"] // 2
    with urllib.request.urlopen(urllib.request.Request(largest["url"], headers={"Range": f"bytes=0-{half - 1}"})) as got:
        (data / "downloads" / f"{largest['sha256']}.part").write_bytes(got.read())

    # What an install from before the helper was renamed leaves behind.
    app.mkdir(parents=True, exist_ok=True)
    (app / "bluetts-host.exe").write_bytes(b"the old helper")
    run = r"Software\Microsoft\Windows\CurrentVersion\Run"
    with winreg.CreateKey(winreg.HKEY_CURRENT_USER, run) as key:
        winreg.SetValueEx(key, "BlueTTS", 0, winreg.REG_SZ, f'"{app / 'bluetts-host.exe'}" --background')

    log = out.parent / "setup-test.log"
    done = subprocess.run([
        str(out / "BlueTTS-SAPI-Setup.exe"), "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART",
        "/COMPONENTS=app,basic,thorium", f"/LOG={log}",
    ], timeout=1500)
    reader = local / "Programs" / "Thorium" / "Thorium.exe"

    problems = []
    if done.returncode:
        problems.append(f"setup ended with {done.returncode}")
    if not (app / "bluetts-sapi-host.exe").is_file():
        problems.append("the program is not installed")
    if (app / "bluetts-host.exe").exists():
        problems.append("the helper under its old name was left behind")
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, run) as key:
        starts = winreg.QueryValueEx(key, "BlueTTS")[0]
    if starts != f'"{app / 'bluetts-sapi-host.exe'}" --background':
        problems.append(f"starting with Windows still says: {starts}")
    if not reader.is_file():
        problems.append("Thorium Reader is not installed")
    if registered() != str(app / "x64" / "bluetts_sapi.dll"):
        problems.append(f"the voices are not registered: {registered()}")
    for entry in basic:
        path = data / "models" / entry["path"]
        if not path.is_file() or sha256(path) != entry["sha256"]:
            problems.append(f"missing or wrong: {entry['path']}")
    if (data / "downloads").exists():
        problems.append("the download folder was left behind")

    if not problems:
        subprocess.run([str(app / "unins000.exe"), "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"], timeout=300)
        if registered() is not None:
            problems.append("uninstalling left the voices registered")
        if not (data / "models" / largest["path"]).is_file():
            problems.append("a silent uninstall removed the models")

    if problems:
        if log.exists():
            print(log.read_text(encoding="utf-8-sig", errors="replace")[-6000:])
        sys.exit("\n".join(problems))
    print(f"setup installed {len(basic)} model files, resumed {largest['path']}, installed Thorium, and uninstalled")


if __name__ == "__main__":
    main()
