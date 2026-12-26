<#
.SYNOPSIS
    Copies built files to the install directory without COM registration.
.DESCRIPTION
    Copies the DLL, CLI tool, and onnxruntime.dll to the install directory.
    Does NOT register the COM server.
    Useful for iterative development when COM is already registered.

    Requires admin privileges (writes to Program Files). Run from an elevated terminal, or use:

    powershell -ExecutionPolicy Bypass -Command "Start-Process powershell -Verb RunAs -Wait -ArgumentList '-ExecutionPolicy Bypass -File ""dev-deploy-copy-only.ps1""'"

    To verify deployment:
    ls "$env:ProgramFiles\Phonikud TTS SAPI\*.dll"
#>

$ErrorActionPreference = "Stop"

param(
    [string]$BuildProfile = "release",
    [string]$InstallDir = "$env:ProgramFiles\Phonikud TTS SAPI"
)

$repo = Split-Path -Parent $MyInvocation.MyCommand.Path
$target = Join-Path $repo "target\$BuildProfile"

$dllName = "phonikud_sapi.dll"
$dllSource = Join-Path $target $dllName
if (-not (Test-Path $dllSource)) {
    throw "DLL not found at $dllSource. Build first."
}

New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null

Copy-Item $dllSource (Join-Path $InstallDir $dllName) -Force

$ortDlls = @(
    "onnxruntime.dll"
)
foreach ($dll in $ortDlls) {
    $src = Join-Path $target $dll
    if (Test-Path $src) {
        Copy-Item $src (Join-Path $InstallDir $dll) -Force
    }
}

# Copy phonikud-tts.exe if present
$cliExe = Join-Path $target "phonikud-tts.exe"
if (Test-Path $cliExe) {
    Copy-Item $cliExe (Join-Path $InstallDir "phonikud-tts.exe") -Force
}

$modelsSrc = Join-Path $repo "models"
if (-not (Test-Path $modelsSrc)) {
    throw "Models directory not found at $modelsSrc"
}

$modelsDst = Join-Path $InstallDir "models"
if (Test-Path $modelsDst) {
    Remove-Item $modelsDst -Recurse -Force
}
Copy-Item $modelsSrc $modelsDst -Recurse -Force

Write-Host "Copied build output to $InstallDir"
Write-Host "COM registration was not run."
