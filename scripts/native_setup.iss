#ifndef AppVersion
  #error AppVersion is required
#endif
#ifndef BundleDir
  #error BundleDir is required
#endif

[Setup]
AppId={{FDE2B3BE-6873-435B-9FB7-28CE550C2BC0}
AppName=YT-Duo
AppVersion={#AppVersion}
DefaultDirName={localappdata}\Programs\YT-Duo
DefaultGroupName=YT-Duo
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputBaseFilename=YT-Duo-{#AppVersion}-Setup
SetupIconFile=..\src\ytduo\assets\icon.ico
UninstallDisplayIcon={app}\YT-Duo.exe
CloseApplications=yes
RestartApplications=no
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Files]
Source: "{#BundleDir}\YT-Duo.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BundleDir}\worker\*"; DestDir: "{app}\worker"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#BundleDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BundleDir}\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BundleDir}\README.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BundleDir}\installed.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\YT-Duo"; Filename: "{app}\YT-Duo.exe"; IconFilename: "{app}\YT-Duo.exe"; IconIndex: 0

[Run]
Filename: "{app}\YT-Duo.exe"; Description: "Open YT-Duo"; Flags: postinstall nowait skipifsilent
Filename: "{app}\YT-Duo.exe"; Flags: nowait skipifnotsilent
[Tasks]
Name: "removebeta"; Description: "Remove the previous YT-Duo Rust installation"; Check: HasBeta

[Code]
const
  BetaKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{EB59D2F3-1988-447B-A309-9179FC743C97}_is1';

function BetaDirectory: String;
begin
  Result := ExpandConstant('{localappdata}\Programs\YT-Duo Rust');
end;

function BetaUninstaller: String;
var
  RegisteredPath, FileName: String;
begin
  Result := '';
  if not RegQueryStringValue(HKCU64, BetaKey, 'UninstallString', RegisteredPath) then
    Exit;
  RegisteredPath := RemoveQuotes(RegisteredPath);
  FileName := ExtractFileName(RegisteredPath);
  if (CompareText(ExtractFileDir(RegisteredPath), BetaDirectory) = 0) and
     (CompareText(Copy(FileName, 1, 5), 'unins') = 0) and
     (CompareText(ExtractFileExt(FileName), '.exe') = 0) and FileExists(RegisteredPath) then
    Result := RegisteredPath;
end;

function HasBeta: Boolean;
begin
  Result := BetaUninstaller <> '';
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Source, StateDir, Destination, Uninstaller: String;
  ResultCode: Integer;
begin
  if CurStep <> ssPostInstall then
    Exit;
  Source := BetaDirectory + '\.ytduo\native-config.json';
  StateDir := ExpandConstant('{localappdata}\YT-Duo\data\.ytduo');
  Destination := StateDir + '\native-config.json';
  if FileExists(Source) and not FileExists(Destination) then begin
    if not ForceDirectories(StateDir) or not FileCopy(Source, Destination, True) then begin
      Log('Could not migrate the previous YT-Duo preferences. The previous installation was kept.');
      Exit;
    end;
  end;
  if WizardIsTaskSelected('removebeta') then begin
    Uninstaller := BetaUninstaller;
    if Uninstaller <> '' then
      if not Exec(Uninstaller, '/VERYSILENT /NORESTART', BetaDirectory, SW_HIDE, ewWaitUntilTerminated, ResultCode)
         or (ResultCode <> 0) then
        Log('Could not remove the previous YT-Duo Rust installation.');
  end;
end;
