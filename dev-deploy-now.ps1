$ErrorActionPreference = "Stop"
$src = "C:\Users\user\Documents\projects\light-blue-tts-windows\phonikud-sapi\target\debug"
$dst = "C:\Program Files\Phonikud TTS SAPI"
foreach ($f in @("phonikud_sapi.dll", "onnxruntime.dll", "onnxruntime_providers_shared.dll", "DirectML.dll")) {
    $s = Join-Path $src $f
    $d = Join-Path $dst $f
    if (Test-Path $s) {
        Copy-Item $s $d -Force
        Write-Host "Copied $f"
    }
}
