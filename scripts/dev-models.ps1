# Builds dev\models in the layout blue-rs reads. Every file is checked against
# the SHA-256 that MamboTTS pins in its model registry.
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot
$projects = Split-Path $repo
$out = Join-Path $repo 'dev\models'
$registry = Get-Content -Raw (Join-Path $projects 'MamboTTS\crates\mambotts-registry\src\lib.rs')

$blue = 'https://huggingface.co/notmax123/BlueV3-onnx/resolve/d0a0270e60b96d5066cfe7ebed1f7c2872361c43'
$pinned = @{}
foreach ($m in [regex]::Matches($registry, 'blue_file!\(\s*(?:shipped\s+)?"([^"]+)",\s*"([^"]+)",\s*[\d_]+,\s*"([0-9a-f]{64})"')) {
    $pinned[$m.Groups[1].Value] = @{ Url = "$blue/$($m.Groups[2].Value)"; Sha = $m.Groups[3].Value }
}
# Entries written as plain struct literals: int8 step model and int8 RenikudPlus.
foreach ($m in [regex]::Matches($registry, 'url:\s*"([^"]+/(vector_estimator\.int8|model_int8)\.onnx)",\s*size:\s*[\d_]+,\s*sha256:\s*"([0-9a-f]{64})"')) {
    $name = if ($m.Groups[2].Value -eq 'model_int8') { 'renikud-plus.onnx' } else { 'vector_estimator.int8.onnx' }
    $pinned[$name] = @{ Url = $m.Groups[1].Value; Sha = $m.Groups[3].Value }
}

$wanted = 'duration_predictor_style.onnx', 'text_encoder.onnx', 'vocoder.onnx', 'vector_estimator.int8.onnx',
    'vector_estimator.onnx', 'vocab.json', 'tts.json', 'renikud-plus.onnx', 'reference_encoder.onnx'
$wanted += $pinned.Keys | Where-Object { $_ -like 'voices/*' }
$wanted += $pinned.Keys | Where-Object { $_ -like 'polyg2p/*' }

foreach ($name in $wanted) {
    $file = $pinned[$name]
    if (-not $file) { throw "the registry has no entry for $name" }
    $dest = Join-Path $out $name
    New-Item -ItemType Directory -Force (Split-Path $dest) | Out-Null
    if (-not (Test-Path $dest)) {
        $local = @("bluetts-models\onnx\$name", "MamboTTS\crates\mambotts-registry\shipped\$name") |
            ForEach-Object { Join-Path $projects $_ } | Where-Object { Test-Path $_ } | Select-Object -First 1
        if ($local) {
            Copy-Item $local $dest
        } else {
            Write-Host "downloading $name"
            & curl.exe --fail --location --silent --show-error --output $dest $file.Url
            if ($LASTEXITCODE) { throw "download failed: $name" }
        }
    }
    $sha = (Get-FileHash -Algorithm SHA256 $dest).Hash.ToLower()
    if ($sha -ne $file.Sha) { throw "hash mismatch: $name (got $sha)" }
}
$size = (Get-ChildItem -Recurse -File $out | Measure-Object -Sum Length).Sum
Write-Host ("{0} files verified, {1:N0} MB in {2}" -f $wanted.Count, ($size / 1MB), $out)
