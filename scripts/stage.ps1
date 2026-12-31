# Copies the release builds into dev\bin, laid out as an installed app:
# the helper and ONNX Runtime at the top, one DLL folder per bitness.
param([switch]$SkipHost)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot
$bin = Join-Path $repo 'dev\bin'
$ort = Join-Path (Split-Path $repo) 'phonikud-tts-sapi\ort-directml-1.24.3\lib'

function Copy-Built($from, $to) {
    if (-not (Test-Path $from)) { throw "not built: $from" }
    New-Item -ItemType Directory -Force (Split-Path $to) | Out-Null
    if ((Test-Path $to) -and (Get-FileHash $from).Hash -eq (Get-FileHash $to).Hash) { return }
    # A program holding the voice DLL open still lets it be renamed. Leftovers
    # go the next time, once nothing has them open.
    Get-ChildItem "$to.old-*" -ErrorAction SilentlyContinue | Remove-Item -ErrorAction SilentlyContinue
    try { Copy-Item $from $to -Force }
    catch [IO.IOException] {
        Move-Item $to "$to.old-$(Get-Random)"
        Copy-Item $from $to
    }
}
Copy-Built (Join-Path $repo 'target\x86_64-pc-windows-msvc\release\bluetts_sapi.dll') "$bin\x64\bluetts_sapi.dll"
Copy-Built (Join-Path $repo 'target\i686-pc-windows-msvc\release\bluetts_sapi.dll') "$bin\x86\bluetts_sapi.dll"
if (-not $SkipHost) {
    # Only the helper this folder started; it would hold the files open.
    Get-Process bluetts-sapi-host -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -eq (Join-Path $bin 'bluetts-sapi-host.exe') } | Stop-Process -Force
    Start-Sleep -Milliseconds 300
    Copy-Built (Join-Path $repo 'target\release\bluetts-sapi-host.exe') "$bin\bluetts-sapi-host.exe"
    foreach ($dll in 'onnxruntime.dll', 'onnxruntime_providers_shared.dll', 'DirectML.dll') {
        Copy-Built (Join-Path $ort $dll) "$bin\$dll"
    }
}
