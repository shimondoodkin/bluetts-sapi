; Test harness for download.iss.inc, driven by test_download.py. It installs
; nothing: it downloads one file, writes the outcome to /result= and stops.
[Setup]
AppName=BlueTTS download test
AppVersion=1
CreateAppDir=no
Uninstallable=no
PrivilegesRequired=lowest
OutputBaseFilename=test-download
OutputDir={#OUT}
DisableReadyPage=no

[Code]
#include "download.iss.inc"

procedure InitializeWizard;
begin
  FetchInit;
end;

function NextButtonClick(Page: Integer): Boolean;
var Why, Outcome: String;
begin
  Result := True;
  if Page <> wpReady then Exit;
  Why := '';
  FetchPage.Show;
  try
    if Fetch(ExpandConstant('{param:url}'), ExpandConstant('{param:sha}'), ExpandConstant('{param:folder}'),
        StrToInt(ExpandConstant('{param:size}')), 0, StrToInt(ExpandConstant('{param:size}')), Why) then
      Outcome := 'ok'
    else if FetchStopped then
      Outcome := 'stopped'
    else
      Outcome := 'failed: ' + Why;
  finally
    FetchPage.Hide;
  end;
  SaveStringToFile(ExpandConstant('{param:result}'), Outcome, False);
  Result := False;
end;

procedure DeinitializeSetup;
begin
  StopCurl;
end;
