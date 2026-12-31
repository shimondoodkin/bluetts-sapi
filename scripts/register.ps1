# Copies the builds to dev\bin, registers the DLL for 64-bit and 32-bit
# programs and links the developer models into %LOCALAPPDATA%\BlueTTS-SAPI.
# Needs an administrator: run from an ordinary window, it asks Windows for one.
# -Unregister removes the registration and the link.
param([switch]$Unregister)
$ErrorActionPreference = 'Stop'
$me = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    # -NoExit keeps the new window open, so the result can be read.
    $arguments = "-NoProfile -NoExit -ExecutionPolicy Bypass -File `"$PSCommandPath`""
    if ($Unregister) { $arguments += ' -Unregister' }
    Start-Process (Get-Process -Id $PID).Path -Verb RunAs -ArgumentList $arguments
    'Asked Windows for administrator rights; the result appears in the new window.'
    return
}
$repo = Split-Path $PSScriptRoot

$data = Join-Path $env:LOCALAPPDATA 'BlueTTS-SAPI'
$link = Join-Path $data 'models'
if (-not $Unregister) {
    & (Join-Path $PSScriptRoot 'stage.ps1')
    # Until there is a downloader, programs use the developer models.
    if (-not (Test-Path $link)) {
        New-Item -ItemType Directory -Force $data | Out-Null
        New-Item -ItemType Junction -Path $link -Target (Join-Path $repo 'dev\models') | Out-Null
        "models linked: $link"
    }
} elseif ((Test-Path $link) -and (Get-Item $link).LinkType -eq 'Junction') {
    (Get-Item $link).Delete()   # the link only, never what it points to
}

foreach ($target in @(
        @{ Arch = 'x64'; Regsvr = "$env:SystemRoot\System32\regsvr32.exe" },
        @{ Arch = 'x86'; Regsvr = "$env:SystemRoot\SysWOW64\regsvr32.exe" })) {
    $dll = Join-Path $repo "dev\bin\$($target.Arch)\bluetts_sapi.dll"
    $arguments = @('/s')
    if ($Unregister) { $arguments += '/u' }
    $arguments += "`"$dll`""
    $process = Start-Process $target.Regsvr -ArgumentList $arguments -Wait -PassThru
    if ($process.ExitCode) { throw "regsvr32 ($($target.Arch)) failed with $($process.ExitCode)" }
    "$(if ($Unregister) { 'unregistered' } else { 'registered' }) $($target.Arch): $dll"
}
