; One script for every installer; installer\build.py compiles it once per KIND:
;   setup       the program, then downloads what is ticked
;   app         the program only, offline
;   basic|full|voice   a set of models, offline
;   cuda|openvino      an extra runtime, offline
; Everything goes into the user's own folders. Only making the voices appear in
; programs needs an administrator, asked for once.

#if KIND == "setup"
  #define Title "BlueTTS Setup"
  #define Output "BlueTTS-Setup"
#elif KIND == "app"
  #define Title "BlueTTS"
  #define Output "BlueTTS-App-Offline"
#elif KIND == "basic"
  #define Title "BlueTTS voices and speech models"
  #define Output "BlueTTS-Models"
#elif KIND == "full"
  #define Title "BlueTTS full-size model"
  #define Output "BlueTTS-Models-FullSize"
#elif KIND == "voice"
  #define Title "BlueTTS voice-making model"
  #define Output "BlueTTS-Models-VoiceMaking"
#elif KIND == "cuda"
  #define Title "BlueTTS NVIDIA CUDA runtime"
  #define Output "BlueTTS-Runtime-CUDA"
#else
  #define Title "BlueTTS Intel OpenVINO runtime"
  #define Output "BlueTTS-Runtime-OpenVINO"
#endif

#define IsProgram (KIND == "setup" || KIND == "app")
#define IsModels (KIND == "basic" || KIND == "full" || KIND == "voice")
#define IsRuntime (KIND == "cuda" || KIND == "openvino")

[Setup]
#if IsProgram
AppId=BlueTTS
#else
AppId=BlueTTS-{#KIND}
#endif
AppName={#Title}
AppVersion={#VERSION}
AppPublisher=BlueTTS for Windows
OutputBaseFilename={#Output}
OutputDir={#OUT}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
DisableProgramGroupPage=yes
WizardStyle=modern
SetupIconFile={#ICON}
#if IsProgram
DefaultDirName={localappdata}\Programs\BlueTTS
UninstallDisplayIcon={app}\bluetts-host.exe
#elif IsModels
DefaultDirName={localappdata}\BlueTTS\models
DisableDirPage=yes
; Model weights hardly compress.
Compression=none
#else
DefaultDirName={code:InstalledApp}\runtimes\{#KIND}
DisableDirPage=yes
#endif

#if KIND == "setup"
[Types]
Name: "custom"; Description: "Choose what to install"; Flags: iscustom

[Components]
; The order here is the order of the list's rows, used by the code below.
Name: "app"; Description: "BlueTTS voice engine"; Types: custom; Flags: fixed
Name: "basic"; Description: "Voices and speech models ({#BASIC_MB} MB download)"; Types: custom
Name: "voice"; Description: "Adding your own voice ({#VOICE_MB} MB download)"; Types: custom
Name: "full"; Description: "Full-size model, for graphics cards ({#FULL_MB} MB download)"
Name: "openvino"; Description: "Faster on Intel graphics: OpenVINO (includes the full-size model)"
Name: "cuda"; Description: "Fastest on NVIDIA: CUDA (includes the full-size model; needs CUDA 12 and cuDNN 9)"
#endif

#if IsProgram
[Files]
Source: "{#BIN}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{userprograms}\BlueTTS settings"; Filename: "{app}\bluetts-host.exe"; Parameters: "--settings"

[Registry]
Root: HKCU; Subkey: "Software\BlueTTS"; ValueType: string; ValueName: "InstallDir"; ValueData: "{app}"; Flags: uninsdeletevalue

[Run]
Filename: "{app}\bluetts-host.exe"; Parameters: "--settings"; Description: "Open the BlueTTS settings"; Flags: postinstall nowait skipifsilent unchecked
#endif

#if IsModels || IsRuntime
[Files]
#include MODEL_OR_RUNTIME_FILES
#endif

[Code]
#if IsProgram
function Regsvr(Dll: String; Uninstall: Boolean; Sys: String): String;
var Flags: String;
begin
  Flags := '/s ';
  if Uninstall then Flags := '/s /u ';
  Result := '"' + ExpandConstant(Sys) + '\regsvr32.exe" ' + Flags + '"' + ExpandConstant('{app}\') + Dll + '"';
end;

// Both voice DLLs in one step, so Windows asks for an administrator once.
function RegisterVoices(Uninstall: Boolean): Boolean;
var Command: String; Code: Integer;
begin
  Command := '/s /c "' + Regsvr('x64\bluetts_sapi.dll', Uninstall, '{sys}') + ' && ' +
    Regsvr('x86\bluetts_sapi.dll', Uninstall, '{syswow64}') + '"';
  Result := ShellExec('runas', ExpandConstant('{cmd}'), Command, '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0);
end;

procedure StopHelper;
var Code: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/f /im bluetts-host.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  if Step = usUninstall then begin
    StopHelper;
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'BlueTTS');
    if not RegisterVoices(True) then
      SuppressibleMsgBox('The voices could not be removed from Windows'' list without an administrator.', mbInformation, MB_OK, IDOK);
  end;
end;

procedure Registered;
begin
  if not RegisterVoices(False) then
    SuppressibleMsgBox('BlueTTS is installed, but the voices do not appear in other programs yet: ' +
      'Windows needs an administrator for that. Run this installer again with one to add them.',
      mbInformation, MB_OK, IDOK);
end;
#endif

#if KIND == "setup"
const
  Basic = 1; Voice = 2; Full = 3; OpenVino = 4; Cuda = 5;
  Models = 'https://huggingface.co/{#REPO}/resolve/{#REVISION}/';
  Release = 'https://github.com/shimondoodkin/light-blue-tts-sapi/releases/download/{#TAG}/';

var
  Download: TDownloadWizardPage;
  Paths, Temps: TStringList;

function HasCard(Maker: String): Boolean;
var Names: TArrayOfString; I: Integer; Key, Card: String;
begin
  Result := False;
  Key := 'SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}';
  if RegGetSubkeyNames(HKLM, Key, Names) then
    for I := 0 to GetArrayLength(Names) - 1 do
      if RegQueryStringValue(HKLM, Key + '\' + Names[I], 'DriverDesc', Card) then
        if Pos(Maker, Card) > 0 then Result := True;
end;

procedure Unavailable(Row: Integer; Why: String);
begin
  WizardForm.ComponentsList.Checked[Row] := False;
  WizardForm.ComponentsList.ItemEnabled[Row] := False;
  WizardForm.ComponentsList.ItemSubItem[Row] := Why;
end;

var
  Offered: Boolean;

procedure CurPageChanged(Page: Integer);
begin
  if Page <> wpSelectComponents then Exit;
  if not HasCard('NVIDIA') then Unavailable(Cuda, 'no NVIDIA card');
  if not HasCard('Intel') then Unavailable(OpenVino, 'no Intel graphics')
  else if not Offered then WizardForm.ComponentsList.Checked[OpenVino] := True;
  Offered := True;
end;

procedure InitializeWizard;
begin
  Download := CreateDownloadPage('Downloading', 'This can take a while; the files are large.', nil);
  Paths := TStringList.Create;
  Temps := TStringList.Create;
end;

function Wanted(Part: String): Boolean;
begin
  Result := WizardIsComponentSelected(Part) or
    ((Part = 'full') and (WizardIsComponentSelected('cuda') or WizardIsComponentSelected('openvino')));
end;

// Queues a model file unless the user already has exactly it.
procedure AddModel(Path, Sha, Part: String);
var Target, Temp, Url: String;
begin
  if not Wanted(Part) then Exit;
  Target := ExpandConstant('{localappdata}\BlueTTS\models\') + Path;
  StringChangeEx(Target, '/', '\', True);
  if FileExists(Target) then
    if GetSHA256OfFile(Target) = Sha then Exit;
  Temp := 'model' + IntToStr(Paths.Count);
  Url := Models + Path;
  Download.Add(Url, Temp, Sha);
  Paths.Add(Target);
  Temps.Add(Temp);
end;

#include MODEL_LIST

function NextButtonClick(Page: Integer): Boolean;
begin
  Result := True;
  if Page <> wpReady then Exit;
  Download.Clear;
  Paths.Clear;
  Temps.Clear;
  AddModels;
  if Wanted('openvino') then
    Download.Add(Release + 'BlueTTS-Runtime-OpenVINO.exe', 'openvino.exe', '{#OPENVINO_SHA}');
  if Wanted('cuda') then
    Download.Add(Release + 'BlueTTS-Runtime-CUDA.exe', 'cuda.exe', '{#CUDA_SHA}');
  Download.Show;
  try
    try
      Download.Download;
    except
      if not Download.AbortedByUser then
        SuppressibleMsgBox('A download failed: ' + GetExceptionMessage +
          #13#10#13#10'Try again, untick it, or use the offline installers.', mbCriticalError, MB_OK, IDOK);
      Result := False;
    end;
  finally
    Download.Hide;
  end;
end;

procedure Runtime(Name: String);
var Code: Integer;
begin
  if not Wanted(Name) then Exit;
  if not (Exec(ExpandConstant('{tmp}\') + Name + '.exe', '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART', '', SW_SHOW,
      ewWaitUntilTerminated, Code) and (Code = 0)) then
    SuppressibleMsgBox('The ' + Name + ' runtime did not install.', mbError, MB_OK, IDOK);
end;

procedure CurStepChanged(Step: TSetupStep);
var I: Integer; From: String;
begin
  if Step <> ssPostInstall then Exit;
  for I := 0 to Paths.Count - 1 do begin
    From := ExpandConstant('{tmp}\') + Temps[I];
    ForceDirectories(ExtractFileDir(Paths[I]));
    DeleteFile(Paths[I]);
    if not RenameFile(From, Paths[I]) then
      if not CopyFile(From, Paths[I], False) then
        SuppressibleMsgBox('Could not write ' + Paths[I], mbError, MB_OK, IDOK);
  end;
  Runtime('openvino');
  Runtime('cuda');
  Registered;
end;
#endif

#if KIND == "app"
procedure CurStepChanged(Step: TSetupStep);
begin
  if Step = ssPostInstall then Registered;
end;
#endif

#if IsRuntime
function InstalledApp(Param: String): String;
begin
  if not RegQueryStringValue(HKCU, 'Software\BlueTTS', 'InstallDir', Result) then
    Result := ExpandConstant('{localappdata}\Programs\BlueTTS');
end;

function InitializeSetup: Boolean;
begin
  Result := FileExists(AddBackslash(InstalledApp('')) + 'bluetts-host.exe');
  if not Result then
    SuppressibleMsgBox('Install BlueTTS first, then this.', mbCriticalError, MB_OK, IDOK);
end;
#endif
