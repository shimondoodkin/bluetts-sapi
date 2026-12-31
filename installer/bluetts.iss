; One script for every installer; installer\build.py compiles it once per KIND:
;   setup       the program, then downloads what is ticked
;   app         the program only, offline
;   basic|full|voice   a set of models, offline
;   cuda|openvino      an extra runtime, offline
; Everything goes into the user's own folders. Only making the voices appear in
; programs needs an administrator, asked for once.

#if KIND == "setup"
  #define Title "BlueTTS SAPI Setup"
  #define Output "BlueTTS-SAPI-Setup"
#elif KIND == "app"
  #define Title "BlueTTS SAPI"
  #define Output "BlueTTS-SAPI-App-Offline"
#elif KIND == "basic"
  #define Title "BlueTTS SAPI voices and speech models"
  #define Output "BlueTTS-SAPI-Models"
#elif KIND == "full"
  #define Title "BlueTTS SAPI full-size model"
  #define Output "BlueTTS-SAPI-Models-FullSize"
#elif KIND == "voice"
  #define Title "BlueTTS SAPI voice-making model"
  #define Output "BlueTTS-SAPI-Models-VoiceMaking"
#elif KIND == "cuda"
  #define Title "BlueTTS SAPI NVIDIA CUDA runtime"
  #define Output "BlueTTS-SAPI-Runtime-CUDA"
#else
  #define Title "BlueTTS SAPI Intel OpenVINO runtime"
  #define Output "BlueTTS-SAPI-Runtime-OpenVINO"
#endif

#define IsProgram (KIND == "setup" || KIND == "app")
#define IsModels (KIND == "basic" || KIND == "full" || KIND == "voice")
#define IsRuntime (KIND == "cuda" || KIND == "openvino")

; Offered for trying the voices out. It is EDRLab's program, fetched from their
; own release and checked against that release's fingerprint.
#define THORIUM_VERSION "3.5.1"
#define THORIUM_URL "https://github.com/edrlab/thorium-reader/releases/download/v3.5.1/Thorium-3.5.1-x64.exe"
#define THORIUM_SHA "ad33003c0648b8f8f91cb9368b457701f23b1ed9443b01c94934f756f7ed98fd"
#define THORIUM_SIZE 123492600

[Setup]
#if IsProgram
AppId=BlueTTS
#else
AppId=BlueTTS-{#KIND}
#endif
AppName={#Title}
AppVersion={#VERSION}
AppPublisher=BlueTTS SAPI
OutputBaseFilename={#Output}
OutputDir={#OUT}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
DisableProgramGroupPage=yes
WizardStyle=modern
; Two copies of one installer would write the same files.
SetupMutex=BlueTTSSetup-{#KIND}
SetupIconFile={#ICON}
#if IsProgram
DefaultDirName={localappdata}\Programs\BlueTTS
UninstallDisplayIcon={app}\bluetts-sapi-host.exe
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
Name: "app"; Description: "BlueTTS SAPI voice engine"; Types: custom; Flags: fixed
Name: "basic"; Description: "Voices and speech models ({#BASIC_MB} MB download)"; Types: custom
Name: "voice"; Description: "Adding your own voice ({#VOICE_MB} MB download)"; Types: custom
Name: "full"; Description: "Full-size model, for graphics cards ({#FULL_MB} MB download)"
Name: "openvino"; Description: "Faster on Intel graphics: OpenVINO (includes the full-size model)"
Name: "cuda"; Description: "Fastest on NVIDIA: CUDA (includes the full-size model; needs CUDA 12 and cuDNN 9)"
Name: "thorium"; Description: "Thorium Reader {#THORIUM_VERSION}, a free e-book reader that reads aloud, by EDRLab (118 MB download)"
#endif

#if IsProgram
[Files]
Source: "{#BIN}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[InstallDelete]
; The shortcut's name before the program was called BlueTTS SAPI.
Type: files; Name: "{userprograms}\BlueTTS settings.lnk"
; The helper's name before it was bluetts-sapi-host.
Type: files; Name: "{app}\bluetts-host.exe"

[Icons]
Name: "{userprograms}\BlueTTS SAPI settings"; Filename: "{app}\bluetts-sapi-host.exe"; Parameters: "--settings"

[Registry]
Root: HKCU; Subkey: "Software\BlueTTS"; ValueType: string; ValueName: "InstallDir"; ValueData: "{app}"; Flags: uninsdeletevalue

[Run]
Filename: "{app}\bluetts-sapi-host.exe"; Parameters: "--settings"; Description: "Open the BlueTTS SAPI settings"; Flags: postinstall nowait skipifsilent unchecked
#endif

#if IsModels || IsRuntime
[Files]
#include MODEL_OR_RUNTIME_FILES
#endif

[Code]
#if KIND == "setup"
#include "download.iss.inc"
#endif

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
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/f /im bluetts-sapi-host.exe /im bluetts-host.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

// A link, such as the developer's to his own models: what it points to stays.
function IsLink(Folder: String): Boolean;
var Found: TFindRec;
begin
  Result := False;
  if not FindFirst(Folder, Found) then Exit;
  Result := Found.Attributes and $400 <> 0;
  FindClose(Found);
end;

procedure RemoveDownloads;
var Data: String;
begin
  Data := ExpandConstant('{localappdata}\BlueTTS\');
  DelTree(Data + 'downloads', True, True, True);
  if not DirExists(Data + 'models') or IsLink(Data + 'models') then Exit;
  if SuppressibleMsgBox('Delete the downloaded speech models too? Your own voices stay.',
      mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES then
    DelTree(Data + 'models', True, True, True);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  if Step = usPostUninstall then RemoveDownloads;
  if Step = usUninstall then begin
    StopHelper;
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'BlueTTS');
    if not RegisterVoices(True) then
      SuppressibleMsgBox('The voices could not be removed from Windows'' list without an administrator.', mbInformation, MB_OK, IDOK);
  end;
end;

// A running helper would hold its file, and one under the old name would not
// be noticed as in use.
function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopHelper;
  Result := '';
end;

// Starting with Windows, if the user chose it, must name the helper of today.
procedure KeepStarting;
var Old: String;
begin
  if RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'BlueTTS', Old) then
    RegWriteStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'BlueTTS',
      '"' + ExpandConstant('{app}\bluetts-sapi-host.exe') + '" --background');
end;

procedure Registered;
begin
  KeepStarting;
  if not RegisterVoices(False) then
    SuppressibleMsgBox('BlueTTS SAPI is installed, but the voices do not appear in other programs yet: ' +
      'Windows needs an administrator for that. Run this installer again with one to add them.',
      mbInformation, MB_OK, IDOK);
end;
#endif

#if KIND == "setup"
const
  Basic = 1; Voice = 2; Full = 3; OpenVino = 4; Cuda = 5; Thorium = 6;
  Release = 'https://github.com/shimondoodkin/bluetts-sapi/releases/download/{#TAG}/';

var
  // Used only where Windows has no curl.
  Download: TDownloadWizardPage;
  // What to fetch: where each file goes, from where, what it must be and,
  // once fetched, where it waits until the program is installed.
  Targets, Urls, Shas, Sources: TStringList;
  Sizes: array of Integer;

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

function HasThorium: Boolean;
begin
  Result := FileExists(ExpandConstant('{localappdata}\Programs\Thorium\Thorium.exe')) or
    FileExists(ExpandConstant('{commonpf}\Thorium\Thorium.exe'));
end;

procedure CurPageChanged(Page: Integer);
begin
  if Page <> wpSelectComponents then Exit;
  if HasThorium then Unavailable(Thorium, 'already installed');
  if not HasCard('NVIDIA') then Unavailable(Cuda, 'no NVIDIA card');
  if not HasCard('Intel') then Unavailable(OpenVino, 'no Intel graphics')
  else if not Offered then WizardForm.ComponentsList.Checked[OpenVino] := True;
  Offered := True;
end;

procedure InitializeWizard;
begin
  Download := CreateDownloadPage('Downloading', 'This can take a while; the files are large.', nil);
  FetchInit;
  Targets := TStringList.Create;
  Urls := TStringList.Create;
  Shas := TStringList.Create;
  Sources := TStringList.Create;
end;

function Wanted(Part: String): Boolean;
begin
  Result := WizardIsComponentSelected(Part) or
    ((Part = 'full') and (WizardIsComponentSelected('cuda') or WizardIsComponentSelected('openvino')));
end;

procedure AddFile(Target, Url, Sha: String; Size: Integer);
var N: Integer;
begin
  N := Targets.Count;
  Targets.Add(Target);
  Urls.Add(Url);
  Shas.Add(Sha);
  Sources.Add('');
  SetArrayLength(Sizes, N + 1);
  Sizes[N] := Size;
end;

// Queues a model file unless the user already has exactly it.
procedure AddModel(Path, Url, Sha: String; Size: Integer; Part: String);
var Target: String;
begin
  if not Wanted(Part) then Exit;
  Target := ExpandConstant('{localappdata}\BlueTTS\models\') + Path;
  StringChangeEx(Target, '/', '\', True);
  if Matches(Target, Sha) then Exit;
  AddFile(Target, Url, Sha, Size);
end;

#include MODEL_LIST

function Downloads: String;
begin
  Result := ExpandConstant('{localappdata}\BlueTTS\downloads\');
end;

// Fetches the queue with curl. What has arrived is kept for the next try.
function FetchAll: Boolean;
var I, Before, Total: Integer; Why, Name: String;
begin
  Result := True;
  Total := 0;
  for I := 0 to Targets.Count - 1 do
    Total := Total + Sizes[I];
  Before := 0;
  FetchStopped := False;
  FetchPage.Show;
  try
    for I := 0 to Targets.Count - 1 do begin
      Name := ExtractFileName(Targets[I]);
      FetchPage.SetText(Format('File %d of %d: %s', [I + 1, Targets.Count, Name]), '');
      FetchPage.SetProgress(Before div 1024, Total div 1024);
      if not Fetch(Urls[I], Shas[I], Downloads, Sizes[I], Before, Total, Why) then begin
        Result := False;
        if not FetchStopped then
          SuppressibleMsgBox('Could not download ' + Name + ': ' + Why + #13#10#13#10 +
            'What has arrived is kept: press Install to carry on, even after closing setup. ' +
            'You can also untick it, or use the offline installers.', mbCriticalError, MB_OK, IDOK);
        Break;
      end;
      Sources[I] := Downloads + Shas[I];
      Before := Before + Sizes[I];
    end;
  finally
    FetchPage.Hide;
  end;
end;

function DownloadAll: Boolean;
var I: Integer;
begin
  Result := True;
  Download.Clear;
  for I := 0 to Targets.Count - 1 do begin
    Download.Add(Urls[I], 'file' + IntToStr(I), Shas[I]);
    Sources[I] := ExpandConstant('{tmp}\file') + IntToStr(I);
  end;
  Download.Show;
  try
    try
      Download.Download;
    except
      if not Download.AbortedByUser then
        SuppressibleMsgBox('A download failed: ' + GetExceptionMessage + #13#10#13#10 +
          'Try again, untick it, or use the offline installers.', mbCriticalError, MB_OK, IDOK);
      Result := False;
    end;
  finally
    Download.Hide;
  end;
end;

function NextButtonClick(Page: Integer): Boolean;
begin
  Result := True;
  if Page <> wpReady then Exit;
  Targets.Clear;
  Urls.Clear;
  Shas.Clear;
  Sources.Clear;
  AddModels;
  if Wanted('openvino') then
    AddFile(ExpandConstant('{tmp}\openvino.exe'), Release + 'BlueTTS-SAPI-Runtime-OpenVINO.exe', '{#OPENVINO_SHA}', {#OPENVINO_SIZE});
  if Wanted('cuda') then
    AddFile(ExpandConstant('{tmp}\cuda.exe'), Release + 'BlueTTS-SAPI-Runtime-CUDA.exe', '{#CUDA_SHA}', {#CUDA_SIZE});
  if WizardIsComponentSelected('thorium') then
    AddFile(ExpandConstant('{tmp}\thorium.exe'), '{#THORIUM_URL}', '{#THORIUM_SHA}', {#THORIUM_SIZE});
  if HaveCurl then Result := FetchAll
  else Result := DownloadAll;
end;

// Puts what was fetched where it belongs.
procedure Place;
var I, J: Integer; Again: Boolean;
begin
  for I := 0 to Targets.Count - 1 do begin
    // Two targets can want the same file: copy it until the last one.
    Again := False;
    for J := I + 1 to Targets.Count - 1 do
      if Shas[J] = Shas[I] then Again := True;
    ForceDirectories(ExtractFileDir(Targets[I]));
    DeleteFile(Targets[I]);
    if Again or not RenameFile(Sources[I], Targets[I]) then
      if not CopyFile(Sources[I], Targets[I], False) then
        SuppressibleMsgBox('Could not write ' + Targets[I], mbError, MB_OK, IDOK);
  end;
  DelTree(Downloads, True, True, True);
end;

procedure Runtime(Name: String);
var Code: Integer;
begin
  if not Wanted(Name) then Exit;
  if not (Exec(ExpandConstant('{tmp}\') + Name + '.exe', '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART', '', SW_SHOW,
      ewWaitUntilTerminated, Code) and (Code = 0)) then
    SuppressibleMsgBox('The ' + Name + ' runtime did not install.', mbError, MB_OK, IDOK);
end;

// Its own installer, quietly and for this user, as BlueTTS SAPI is.
procedure InstallThorium;
var Code: Integer;
begin
  if not WizardIsComponentSelected('thorium') then Exit;
  WizardForm.StatusLabel.Caption := 'Installing Thorium Reader...';
  if not (ShellExec('', ExpandConstant('{tmp}\thorium.exe'), '/S /currentuser', '', SW_SHOW,
      ewWaitUntilTerminated, Code) and (Code = 0)) then
    SuppressibleMsgBox('Thorium Reader did not install. You can get it from thorium.edrlab.org.',
      mbError, MB_OK, IDOK);
end;

procedure CurStepChanged(Step: TSetupStep);
begin
  if Step <> ssPostInstall then Exit;
  Place;
  Runtime('openvino');
  Runtime('cuda');
  Registered;
  InstallThorium;
end;

procedure DeinitializeSetup;
begin
  StopCurl;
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
  Result := FileExists(AddBackslash(InstalledApp('')) + 'bluetts-sapi-host.exe');
  if not Result then
    SuppressibleMsgBox('Install BlueTTS SAPI first, then this.', mbCriticalError, MB_OK, IDOK);
end;
#endif
