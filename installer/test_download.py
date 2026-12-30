"""Tests the setup's downloader against a server that misbehaves on purpose.

    python installer/test_download.py

Compiles test-download.iss with Inno Setup and runs it silently. Installs
nothing; everything happens in a temporary folder. The Stop button exists only
in a window that is shown, so it is tried on the build machine (where CI is
set), or with --window.
"""
import ctypes
import hashlib
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from ctypes import wintypes
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent
DATA = os.urandom(3_000_000)
SHA = hashlib.sha256(DATA).hexdigest()
REQUESTS: list[tuple[str, int]] = []


class Server(BaseHTTPRequestHandler):
    """/<fault>: cut, stall, damaged, noresume or missing."""

    def log_message(self, format, *args):
        pass

    def do_GET(self):
        fault = self.path.strip("/")
        asked = self.headers.get("Range")
        start = int(asked.split("=")[1].split("-")[0]) if asked else 0
        earlier = sum(1 for name, _ in REQUESTS if name == fault)
        REQUESTS.append((fault, start))
        if fault == "missing":
            self.send_error(404)
            return
        if fault == "noresume":
            start = 0
        body = DATA[start:]
        if fault == "damaged" and earlier == 0:
            body = bytes(len(body))
        self.send_response(206 if start else 200)
        self.send_header("Content-Length", str(len(body)))
        if start:
            self.send_header("Content-Range", f"bytes {start}-{len(DATA) - 1}/{len(DATA)}")
        self.end_headers()
        try:
            if fault == "cut" and earlier < 2:
                self.wfile.write(body[:700_000])  # then the connection closes
            elif fault in ("stall", "stop") and earlier == 0:
                self.wfile.write(body[:700_000])
                self.wfile.flush()
                time.sleep(30)
            else:
                self.wfile.write(body)
        except OSError:
            pass


def press(caption: str) -> bool:
    """Clicks the button with this caption, in a window that need not be shown."""
    user32 = ctypes.windll.user32
    pressed = []
    proc = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)

    def look(window, _):
        text = ctypes.create_unicode_buffer(100)
        # A control of another process answers only WM_GETTEXT.
        user32.SendMessageTimeoutW(window, 0x000D, 100, text, 2, 1000, None)
        if text.value == caption:
            user32.PostMessageW(window, 0x00F5, 0, 0)  # BM_CLICK
            pressed.append(window)
        return True

    def top(window, _):
        user32.EnumChildWindows(window, proc(look), 0)
        return True

    user32.EnumWindows(proc(top), 0)
    return bool(pressed)


def main() -> None:
    iscc = shutil.which("iscc")
    for folder in (os.environ.get("LOCALAPPDATA", "") + r"\Programs", os.environ.get("ProgramFiles(x86)", "")):
        iscc = iscc or shutil.which("iscc", path=folder + r"\Inno Setup 6")
    if not iscc:
        sys.exit("Inno Setup 6 is not installed")

    work = Path(tempfile.mkdtemp(prefix="bluetts-download-test-"))
    subprocess.run([iscc, "/Qp", f"/DOUT={work}", "/DSTALL_SECONDS=4", str(HERE / "test-download.iss")], check=True)
    server = ThreadingHTTPServer(("127.0.0.1", 0), Server)
    server.daemon_threads = True
    threading.Thread(target=server.serve_forever, daemon=True).start()

    def run(fault: str, before: bytes | None = None, window: bool = False) -> tuple[str, bytes | None, list[int]]:
        folder = work / fault
        folder.mkdir(exist_ok=True)
        if before is not None:
            (folder / f"{SHA}.part").write_bytes(before)
        result = folder / "result.txt"
        result.unlink(missing_ok=True)
        REQUESTS.clear()
        command = [
            str(work / "test-download.exe"), *([] if window else ["/VERYSILENT"]), "/SUPPRESSMSGBOXES",
            f"/url=http://127.0.0.1:{server.server_port}/{fault}", f"/sha={SHA}",
            f"/size={len(DATA)}", f"/folder={folder}{os.sep}", f"/result={result}",
        ]
        if window:
            press_through(command, result)
        else:
            subprocess.run(command, timeout=120)
        got = folder / SHA
        return (
            result.read_text() if result.exists() else "no result",
            got.read_bytes() if got.exists() else None,
            [start for _, start in REQUESTS],
        )

    def press_through(command: list[str], result: Path) -> None:
        """Presses Install, then Stop while the server is silent."""
        setup = subprocess.Popen(command)

        def wait(done) -> None:
            for _ in range(300):
                if done():
                    return
                time.sleep(0.1)

        wait(lambda: press("&Install"))
        wait(lambda: REQUESTS)
        time.sleep(1)
        press("Stop download")
        wait(result.exists)
        # The harness stays on its last page; it has nothing more to say.
        subprocess.run(["taskkill", "/f", "/t", "/pid", str(setup.pid)], capture_output=True)
        setup.wait(timeout=30)

    failures = []

    def check(name: str, passed: bool, detail: object) -> None:
        print(f"{'PASS' if passed else 'FAIL'}  {name}")
        if not passed:
            failures.append(name)
            print(f"      {detail}")

    outcome, got, starts = run("whole")
    check("a good download arrives", outcome == "ok" and got == DATA and starts == [0], (outcome, starts))
    outcome, got, starts = run("whole")
    check("a finished file is not downloaded again", outcome == "ok" and starts == [], (outcome, starts))
    outcome, got, starts = run("cut")
    check("a cut connection carries on from where it was",
          outcome == "ok" and got == DATA and starts == [0, 700_000, 1_400_000], (outcome, starts))
    outcome, got, starts = run("stall")
    check("a stalled connection is dropped and resumed",
          outcome == "ok" and got == DATA and starts == [0, 700_000], (outcome, starts))
    outcome, got, starts = run("resumed", before=DATA[:1_000_000])
    check("a part left by an earlier run is completed",
          outcome == "ok" and got == DATA and starts == [1_000_000], (outcome, starts))
    outcome, got, starts = run("damaged")
    check("damaged data is downloaded again from the start",
          outcome == "ok" and got == DATA and starts == [0, 0], (outcome, starts))
    outcome, got, starts = run("noresume", before=DATA[:1_000_000])
    check("a server that cannot resume gets a fresh download", outcome == "ok" and got == DATA, (outcome, starts))
    outcome, got, starts = run("missing")
    check("a file that is not there gives up with the reason",
          outcome.startswith("failed") and "404" in outcome and got is None and len(starts) == 5, (outcome, starts))

    if os.environ.get("CI") or "--window" in sys.argv:
        outcome, _, _ = run("stop", window=True)
        part = work / "stop" / f"{SHA}.part"
        kept = part.stat().st_size if part.exists() else 0
        # Stopping loses the little that curl had not yet written.
        check("Stop ends the download and keeps what arrived",
              outcome == "stopped" and 600_000 < kept <= 700_000, (outcome, kept))

    server.shutdown()
    shutil.rmtree(work, ignore_errors=True)
    if failures:
        sys.exit(f"{len(failures)} failed")


if __name__ == "__main__":
    main()
