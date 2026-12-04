#ifndef AppVersion
  #error AppVersion is required
#endif
#ifndef BundleDir
  #error BundleDir is required
#endif

[Setup]
AppId={{EB59D2F3-1988-447B-A309-9179FC743C97}
AppName=YT-Duo Rust
AppVersion={#AppVersion}
DefaultDirName={localappdata}\Programs\YT-Duo Rust
DefaultGroupName=YT-Duo Rust
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputBaseFilename=YT-Duo-{#AppVersion}-Rust-Setup
SetupIconFile=..\src\ytduo\assets\icon.ico
UninstallDisplayIcon={app}\YT-Duo-Rust.exe
CloseApplications=yes
RestartApplications=no
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Files]
Source: "{#BundleDir}\YT-Duo-Rust.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BundleDir}\worker\*"; DestDir: "{app}\worker"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#BundleDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BundleDir}\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BundleDir}\README.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BundleDir}\ytduo-rust-installed.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\YT-Duo Rust"; Filename: "{app}\YT-Duo-Rust.exe"; IconFilename: "{app}\YT-Duo-Rust.exe"; IconIndex: 0

[Run]
Filename: "{app}\YT-Duo-Rust.exe"; Description: "Open YT-Duo Rust"; Flags: postinstall nowait skipifsilent
Filename: "{app}\YT-Duo-Rust.exe"; Flags: nowait skipifnotsilent
