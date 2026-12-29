# Puts the extra ONNX Runtime builds beside the helper in dev\bin, from the
# copies the old engine left in this folder's neighbour. Nothing is downloaded.
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot
$from = Join-Path (Split-Path $repo) 'phonikud-tts-sapi\onnxruntime-win-x64-gpu-1.23.2'
$to = Join-Path $repo 'dev\bin\runtimes\cuda'
New-Item -ItemType Directory -Force $to | Out-Null
foreach ($dll in 'onnxruntime.dll', 'onnxruntime_providers_cuda.dll', 'onnxruntime_providers_shared.dll') {
    $source = Get-ChildItem $from -Recurse -Filter $dll | Select-Object -First 1
    if (-not $source) { throw "$dll is not under $from" }
    Copy-Item $source.FullName (Join-Path $to $dll) -Force
}
"CUDA runtime in $to"

# Intel's OpenVINO build, with OpenVINO itself. Its debug DLLs are not needed.
$from = Join-Path (Split-Path $repo) 'lightblue-sapi\ort-openvino-1.24.1\runtimes\win-x64\native'
$to = Join-Path $repo 'dev\bin\runtimes\openvino'
if (-not (Test-Path (Join-Path $from 'onnxruntime.dll'))) { throw "no OpenVINO runtime in $from" }
New-Item -ItemType Directory -Force $to | Out-Null
Get-ChildItem $from -Filter *.dll | Where-Object Name -NotLike '*_debug.dll' | Copy-Item -Destination $to -Force
"OpenVINO runtime in $to"
