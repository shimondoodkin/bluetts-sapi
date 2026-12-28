# Checks the registered voices through SAPI, as a program sees them.
# Run it with both 64-bit and 32-bit PowerShell.
param([ValidateSet('List')] [string]$Action = 'List')
$ErrorActionPreference = 'Stop'
$bits = [IntPtr]::Size * 8

if ($Action -eq 'List') {
    $sapi = New-Object -ComObject SAPI.SpVoice
    $names = @($sapi.GetVoices() | ForEach-Object { $_.GetDescription() })
    $names | ForEach-Object { "  $_" }
    $missing = @('BlueTTS Noa', 'BlueTTS Adam') | Where-Object { $names -notcontains $_ }
    if ($missing) { "FAIL ($bits-bit): missing $($missing -join ', ')"; exit 1 }
    "PASS ($bits-bit): List"
}
