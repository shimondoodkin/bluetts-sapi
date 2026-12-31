# Checks the voices through SAPI, as a program sees them. Run it with both
# 64-bit and 32-bit PowerShell.
#   List       the voices a program is offered (needs scripts\register.ps1)
#   Speak, Events, Cancel, Skip, TwoVoices, or All (= those five)
# -Local registers the DLL for this user only, for the test, so no
# administrator is needed; it uses dev\models and its own helper and pipe.
param(
    [ValidateSet('List', 'Speak', 'Events', 'Cancel', 'Skip', 'TwoVoices', 'All')] [string]$Action = 'List',
    [switch]$Local,
    [string]$Tag = 'main'
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot
$bits = [IntPtr]::Size * 8
$arch = @{ 64 = 'x64'; 32 = 'x86' }[$bits]
$out = Join-Path $repo "dev\out\sapi-$bits"
New-Item -ItemType Directory -Force $out | Out-Null

$engine = '{C8711049-BCA1-47EB-BFA0-A5D626E74FED}'
$classKey = "HKCU:\Software\Classes\CLSID\$engine"
$tokenRoot = 'Software\BlueTTS\TestVoices'

if ($Action -eq 'List') {
    $sapi = New-Object -ComObject SAPI.SpVoice
    $names = @($sapi.GetVoices() | ForEach-Object { $_.GetDescription() })
    $names | ForEach-Object { "  $_" }
    $missing = @('BlueTTS Noa', 'BlueTTS Adam') | Where-Object { $names -notcontains $_ }
    if ($missing) { "FAIL ($bits-bit): missing $($missing -join ', ')"; exit 1 }
    # Chrome and Edge read the OneCore voice category instead.
    $category = New-Object -ComObject SAPI.SpObjectTokenCategory
    $category.SetId('HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Speech_OneCore\Voices', $false)
    $names = @($category.EnumerateTokens() | ForEach-Object { $_.GetDescription() })
    $missing = @('BlueTTS Noa', 'BlueTTS Adam') | Where-Object { $names -notcontains $_ }
    if ($missing) { "FAIL ($bits-bit): Chrome and Edge do not see $($missing -join ', ')"; exit 1 }
    "PASS ($bits-bit): List"
    exit 0
}

if ($Local) {
    $env:BLUETTS_SAPI_HOME = Join-Path $repo 'dev'
    $env:BLUETTS_SAPI_PIPE = '\\.\pipe\bluetts-sapitest'
}

function Get-TokenId($voice) { "HKEY_CURRENT_USER\$tokenRoot\$voice" }

function Register-Local {
    $server = New-Item "$classKey\InprocServer32" -Force
    Set-Item $server.PSPath (Join-Path $repo "dev\bin\$arch\bluetts_sapi.dll")
    Set-ItemProperty $server.PSPath ThreadingModel Both
    foreach ($voice in 'noa', 'adam') {
        $key = "HKCU:\$tokenRoot\$voice"
        New-Item "$key\Attributes" -Force | Out-Null
        Set-Item $key "BlueTTS $voice"
        Set-ItemProperty $key CLSID $engine
        # As the enumerator writes them; SAPI will not speak without a language.
        Set-ItemProperty "$key\Attributes" Name "BlueTTS $voice"
        Set-ItemProperty "$key\Attributes" Language '40D;409;407;40A;410;419'
    }
}

function Unregister-Local {
    Remove-Item $classKey -Recurse -Force -ErrorAction SilentlyContinue
    Remove-Item "HKCU:\$tokenRoot" -Recurse -Force -ErrorAction SilentlyContinue
}

function New-Voice($voice, $wav) {
    $sapi = New-Object -ComObject SAPI.SpVoice
    $token = New-Object -ComObject SAPI.SpObjectToken
    $token.SetId((Get-TokenId $voice))
    $sapi.Voice = $token
    $stream = New-Object -ComObject SAPI.SpFileStream
    $stream.Format.Type = 34   # 44.1 kHz 16-bit mono
    $stream.Open($wav, 3)
    $sapi.AudioOutputStream = $stream
    $sapi, $stream
}

function Test-Wav($wav) {
    $bytes = [IO.File]::ReadAllBytes($wav)
    $seconds = ($bytes.Length - 44) / 88200
    $peak = 0
    for ($i = 44; $i -lt $bytes.Length - 1; $i += 2) {
        $sample = [Math]::Abs([int][BitConverter]::ToInt16($bytes, $i))
        if ($sample -gt $peak) { $peak = $sample }
    }
    if ($seconds -le 1) { throw "$wav is only $seconds s" }
    if ($peak -lt 1600) { throw "$wav is silent (peak $peak)" }
    '{0}: {1:N1} s, peak {2}' -f (Split-Path $wav -Leaf), $seconds, $peak
}

function Test-Speak {
    $hebrew = -join [char[]](0x5E9, 0x5DC, 0x5D5, 0x5DD, 0x2C, 0x20, 0x5DE, 0x5D4, 0x20, 0x5E9, 0x5DC, 0x5D5, 0x5DE, 0x5DA, 0x20, 0x5D4, 0x5D9, 0x5D5, 0x5DD, 0x3F)
    foreach ($case in @(
            @{ Voice = 'noa'; Text = $hebrew; Name = 'noa-he' },
            @{ Voice = 'adam'; Text = 'Hello, how are you doing today?'; Name = 'adam-en' })) {
        $wav = Join-Path $out "$Tag-$($case.Name).wav"
        $sapi, $stream = New-Voice $case.Voice $wav
        $null = $sapi.Speak($case.Text, 0)
        $stream.Close()
        Test-Wav $wav
    }
    # The helper has no console, so it must be writing its log.
    if ($Local -and -not (Select-String -Quiet 'loaded in' (Join-Path $repo 'dev\log.txt') -ErrorAction SilentlyContinue)) {
        throw 'the helper wrote no log'
    }
}

function Test-Events {
    # Single quotes in the XML: Windows PowerShell drops double quotes from arguments.
    $text = "one two three <bookmark mark='7'/> four five six"
    $probe = Join-Path $repo "target\$(@{ 64 = 'x86_64'; 32 = 'i686' }[$bits])-pc-windows-msvc\release\examples\probe.exe"
    $lines = @(& $probe (Get-TokenId 'noa') $text)
    if ($LASTEXITCODE) { throw "probe failed with $LASTEXITCODE" }
    $words = @($lines | Where-Object { $_ -like 'word *' } | ForEach-Object {
            $null, $at, $length, $null = $_ -split ' '
            $text.Substring([int]$at, [int]$length)
        })
    if (($words -join ' ') -ne 'one two three four five six') { throw "words: $($words -join ' ')`n$($lines -join "`n")" }
    if ($lines -notcontains 'bookmark 7 7') { throw "no bookmark 7:`n$($lines -join "`n")" }
    "events: 6 words at the right places, bookmark 7"
}

function Test-Cancel {
    $sapi, $stream = New-Voice 'noa' (Join-Path $out 'cancel.wav')
    $long = 'This is a sentence that takes a moment. ' * 60
    $null = $sapi.Speak($long, 1)
    Start-Sleep -Seconds 2
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $null = $sapi.Speak('This is the next one.', 3)
    if (-not $sapi.WaitUntilDone(10000)) { throw 'the next request did not finish within 10 s' }
    $stream.Close()
    'cancel: the next request finished {0:N1} s after the purge' -f $watch.Elapsed.TotalSeconds
}

# A program that asks to skip waits for the engine to answer.
function Test-Skip {
    $sapi, $stream = New-Voice 'noa' (Join-Path $out 'skip.wav')
    $null = $sapi.Speak('This is a sentence that takes a moment. ' * 60, 1)
    Start-Sleep -Seconds 2
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $null = $sapi.Skip('Sentence', 1)
    $seconds = $watch.Elapsed.TotalSeconds
    $null = $sapi.Speak('', 3)
    $null = $sapi.WaitUntilDone(10000)
    $stream.Close()
    if ($seconds -gt 3) { throw "Skip did not return for $seconds s" }
    'skip: answered in {0:N2} s' -f $seconds
}

function Test-TwoVoices {
    $shell = (Get-Process -Id $PID).Path
    $runs = 'first', 'second' | ForEach-Object {
        $log = Join-Path $out "$_.log"
        $arguments = "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`" -Action Speak -Tag $_"
        $process = Start-Process $shell $arguments -PassThru -WindowStyle Hidden -RedirectStandardOutput $log
        $null = $process.Handle
        @{ Process = $process; Log = $log }
    }
    foreach ($run in $runs) {
        if (-not $run.Process.WaitForExit(120000)) { throw 'a second program hung' }
        if ($run.Process.ExitCode) { throw "a second program failed:`n$(Get-Content -Raw $run.Log)" }
    }
    'two programs at once: both finished'
}

# A child of TwoVoices finds the registration its parent made.
$register = $Local -and $Tag -eq 'main'
try {
    if ($register) { Register-Local }
    $actions = if ($Action -eq 'All') { 'Speak', 'Events', 'Cancel', 'Skip', 'TwoVoices' } else { $Action }
    foreach ($one in $actions) {
        & "Test-$one"
        "PASS ($bits-bit): $one"
    }
} catch {
    "FAIL ($bits-bit): $_"
    $_.ScriptStackTrace
    exit 1
} finally {
    if ($register) { Unregister-Local }
}
