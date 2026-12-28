# Copies the built DLLs to dev\bin and registers them for 64-bit and 32-bit
# programs. Needs an administrator. -Unregister removes the registration.
#Requires -RunAsAdministrator
param([switch]$Unregister)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot

foreach ($target in @(
        @{ Arch = 'x64'; Triple = 'x86_64-pc-windows-msvc'; Regsvr = "$env:SystemRoot\System32\regsvr32.exe" },
        @{ Arch = 'x86'; Triple = 'i686-pc-windows-msvc'; Regsvr = "$env:SystemRoot\SysWOW64\regsvr32.exe" })) {
    $folder = Join-Path $repo "dev\bin\$($target.Arch)"
    $dll = Join-Path $folder 'bluetts_sapi.dll'
    if (-not $Unregister) {
        $built = Join-Path $repo "target\$($target.Triple)\release\bluetts_sapi.dll"
        if (-not (Test-Path $built)) { throw "not built: $built" }
        New-Item -ItemType Directory -Force $folder | Out-Null
        Copy-Item $built $dll -Force
    }
    $arguments = @('/s')
    if ($Unregister) { $arguments += '/u' }
    $arguments += "`"$dll`""
    $process = Start-Process $target.Regsvr -ArgumentList $arguments -Wait -PassThru
    if ($process.ExitCode) { throw "regsvr32 ($($target.Arch)) failed with $($process.ExitCode)" }
    "$(if ($Unregister) { 'unregistered' } else { 'registered' }) $($target.Arch): $dll"
}
