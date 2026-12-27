; The setup of the 1.3 interface: iscc /DAppVersion=<version> /DSourceDir=<folder with the exe and DLL> /DOutputDir=<folder>
#ifndef AppVersion
  #error AppVersion is not defined
#endif

[Setup]
; Never change AppId: Windows finds the installed copy by it.
AppId={{6E0B8E53-8E6C-4B1E-9C39-7F3B8E0D41C7}
AppName=Steam Cloud File Manager
AppVersion={#AppVersion}
AppPublisher=Flacier
AppPublisherURL=https://github.com/Fldicoahkiin/SteamCloudFileManager
AppSupportURL=https://github.com/Fldicoahkiin/SteamCloudFileManager/issues
; For this user only: no administrator prompt, and the app can update itself in its own folder.
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\SteamCloudFileManager
DisableProgramGroupPage=yes
DisableDirPage=auto
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
LicenseFile=..\..\LICENSE
UninstallDisplayIcon={app}\SteamCloudFileManager.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no
OutputDir={#OutputDir}
OutputBaseFilename=SteamCloudFileManager-{#AppVersion}-windows-x86_64-setup

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#SourceDir}\SteamCloudFileManager.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\steam_api64.dll"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Steam Cloud File Manager"; Filename: "{app}\SteamCloudFileManager.exe"
Name: "{autodesktop}\Steam Cloud File Manager"; Filename: "{app}\SteamCloudFileManager.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\SteamCloudFileManager.exe"; Description: "{cm:LaunchProgram,Steam Cloud File Manager}"; Flags: nowait postinstall skipifsilent
; An update started by the app opens it again.
Filename: "{app}\SteamCloudFileManager.exe"; Flags: nowait; Check: IsUpdate

[Code]
function IsUpdate: Boolean;
begin
  Result := ExpandConstant('{param:UPDATE|0}') = '1';
end;
