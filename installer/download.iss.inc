// Downloads that carry on where they stopped, with Windows' own curl.
// Included in [Code] by bluetts.iss and by the test in test-download.iss.
// A file is downloaded to <folder><sha>.part and renamed to <folder><sha> once
// its fingerprint matches, so a later run of setup finds what an earlier one got.

#ifndef STALL_SECONDS
  // A connection this long without data is dropped and tried again.
  #define STALL_SECONDS "60"
#endif

const
  // Attempts in a row that bring nothing before the user is told.
  FetchAttempts = 5;

var
  FetchPage: TOutputProgressWizardPage;
  FetchStopped: Boolean;

function HaveCurl: Boolean;
begin
  Result := FileExists(ExpandConstant('{sys}\curl.exe'));
end;

procedure FetchStopClick(Sender: TObject);
begin
  FetchStopped := True;
end;

procedure FetchInit;
var Button: TNewButton;
begin
  FetchPage := CreateOutputProgressPage('Downloading',
    'This can take a while; the files are large. A download that is cut off carries on where it stopped.');
  Button := TNewButton.Create(FetchPage);
  Button.Parent := FetchPage.Surface;
  Button.Top := FetchPage.ProgressBar.Top + FetchPage.ProgressBar.Height + ScaleY(12);
  Button.Width := ScaleX(110);
  Button.Height := ScaleY(23);
  Button.Caption := 'Stop download';
  Button.OnClick := @FetchStopClick;
end;

// A copy of curl under our own name, so that stopping it stops no other curl.
function OurCurl: String;
begin
  Result := ExpandConstant('{tmp}\bluetts-curl.exe');
  if not FileExists(Result) then
    CopyFile(ExpandConstant('{sys}\curl.exe'), Result, False);
end;

procedure StopCurl;
var Code: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/f /im bluetts-curl.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

// The size of a file curl may still be writing.
function SizeNow(Path: String): Integer;
var Stream: TFileStream;
begin
  Result := 0;
  if not FileExists(Path) then Exit;
  try
    Stream := TFileStream.Create(Path, fmOpenRead or fmShareDenyNone);
    try
      Result := Stream.Size;
    finally
      Stream.Free;
    end;
  except
  end;
end;

function Matches(Path, Sha: String): Boolean;
begin
  Result := False;
  if FileExists(Path) then
    Result := CompareText(GetSHA256OfFile(Path), Sha) = 0;
end;

// One run of curl, carrying on from what Part holds. Before and Total are the
// bytes of the other files, for the progress bar.
procedure RunCurl(Url, Part: String; Before, Total: Integer; var Why: String);
var Curl, Done, Errors, Command: String; Code: Integer; Text: AnsiString;
begin
  Curl := OurCurl;
  Done := ExpandConstant('{tmp}\curl.done');
  Errors := ExpandConstant('{tmp}\curl.err');
  DeleteFile(Done);
  DeleteFile(Errors);
  // cmd writes Done when curl ends, which is how we know without waiting here.
  Command := '/d /s /c ""' + Curl + '" --location --fail --silent --show-error --continue-at -' +
    ' --connect-timeout 30 --speed-limit 1000 --speed-time {#STALL_SECONDS}' +
    ' --output "' + Part + '" "' + Url + '" 2>"' + Errors + '" & echo x>"' + Done + '""';
  if not Exec(ExpandConstant('{cmd}'), Command, '', SW_HIDE, ewNoWait, Code) then begin
    Why := SysErrorMessage(Code);
    Exit;
  end;
  while not FileExists(Done) do begin
    FetchPage.SetProgress((Before + SizeNow(Part)) div 1024, Total div 1024);
    if FetchStopped then begin
      StopCurl;
      Exit;
    end;
    Sleep(200);
  end;
  if LoadStringFromFile(Errors, Text) then
    if Trim(String(Text)) <> '' then Why := Trim(String(Text));
end;

// Leaves the file of Size bytes and fingerprint Sha at Folder + Sha. False
// when it was stopped, or gave up, with the reason in Why.
function Fetch(Url, Sha, Folder: String; Size, Before, Total: Integer; var Why: String): Boolean;
var Got, Part: String; Had, Failed: Integer;
begin
  Got := Folder + Sha;
  Part := Got + '.part';
  Result := Matches(Got, Sha);
  if Result then Exit;
  DeleteFile(Got);
  ForceDirectories(Folder);
  Why := 'the connection was lost';
  Failed := 0;
  repeat
    Had := SizeNow(Part);
    if Had < Size then
      RunCurl(Url, Part, Before, Total, Why);
    if FetchStopped then Exit;
    if SizeNow(Part) >= Size then begin
      if Matches(Part, Sha) then begin
        Result := RenameFile(Part, Got);
        if not Result then Why := 'cannot rename ' + Part;
        Exit;
      end;
      // Damaged: only starting over can help.
      DeleteFile(Part);
      Why := 'what arrived was damaged';
      Failed := Failed + 1;
    end else if SizeNow(Part) > Had then
      Failed := 0
    else begin
      Failed := Failed + 1;
      // A server that will not resume would refuse this part for ever.
      if Failed = 3 then DeleteFile(Part);
    end;
    FetchPage.SetProgress((Before + SizeNow(Part)) div 1024, Total div 1024);
    Sleep(1000 * Failed);
  until Failed >= FetchAttempts;
end;
