$dest = "C:\Program Files\Phonikud TTS SAPI"
$src = "C:\Users\user\Documents\projects\light-blue-tts-windows\phonikud-sapi\target\release"

regsvr32 /u /s "$dest\phonikud_sapi.dll"
Copy-Item "$src\phonikud_sapi.dll" "$dest\phonikud_sapi.dll" -Force
Copy-Item "$src\onnxruntime.dll" "$dest\onnxruntime.dll" -Force
Copy-Item "$src\phonikud-tts.exe" "$dest\phonikud-tts.exe" -Force
regsvr32 /s "$dest\phonikud_sapi.dll"

Write-Host "Deployed and registered."
reg query "HKLM\SOFTWARE\Microsoft\Speech\Voices\Tokens" 2>&1 | Select-String "Phonikud"
reg query "HKLM\SOFTWARE\Microsoft\Speech_OneCore\Voices\Tokens" 2>&1 | Select-String "Phonikud"
