; Inno Setup script: iscc /DVersion=1.0.0 packaging\windows\textools.iss
; Packs the folder build\win (see .github/workflows/build.yml). Installs for the current user, no
; administrator needed, so the program's own updates run silently: they pass /UPDATE=1, and the
; program is started again afterwards.
#ifndef Version
  #error Pass /DVersion=X.Y.Z
#endif

[Setup]
AppId={{0C1B7A52-6D0B-4F0B-9E41-7F2C35A1D7E8}
AppName=Textools
AppVersion={#Version}
AppVerName=Textools {#Version}
AppPublisher=ssjrocks
AppPublisherURL=https://github.com/ssjrocks/textools
AppSupportURL=https://github.com/ssjrocks/textools/issues
AppUpdatesURL=https://github.com/ssjrocks/textools/releases
DefaultDirName={autopf}\Textools
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir=..\..\dist
OutputBaseFilename=Textools-{#Version}-setup
SetupIconFile=..\..\app\res\textools.ico
UninstallDisplayIcon={app}\textools.exe
UninstallDisplayName=Textools
LicenseFile=..\..\LICENSE
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
ChangesAssociations=yes

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[InstallDelete]
; the previous version's libraries, so nothing stale is left beside the new ones
Type: files; Name: "{app}\*.dll"
Type: filesandordirs; Name: "{app}\plugins"

[Files]
Source: "..\..\build\win\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Textools"; Filename: "{app}\textools.exe"
Name: "{autodesktop}\Textools"; Filename: "{app}\textools.exe"; Tasks: desktopicon

[Registry]
; offers Textools under "Open with" without taking any file type over
Root: HKA; Subkey: "Software\Classes\Applications\textools.exe"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "Textools"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\textools.exe\shell\open\command"; ValueType: string; ValueData: """{app}\textools.exe"" ""%1"""
Root: HKA; Subkey: "Software\Classes\Applications\textools.exe\SupportedTypes"; ValueType: string; ValueName: ".txt"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\textools.exe\SupportedTypes"; ValueType: string; ValueName: ".log"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\textools.exe\SupportedTypes"; ValueType: string; ValueName: ".csv"; ValueData: ""

[Run]
Filename: "{app}\textools.exe"; Description: "{cm:LaunchProgram,Textools}"; Flags: nowait postinstall skipifsilent
Filename: "{app}\textools.exe"; Flags: nowait; Check: IsUpdate

[Code]
function IsUpdate: Boolean;
begin
  Result := ExpandConstant('{param:UPDATE|0}') = '1';
end;

{ The program that started this update is still closing. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  I: Integer;
begin
  Result := '';
  if IsUpdate then
    for I := 1 to 120 do
    begin
      if not CheckForMutexes('TextoolsRunning') then
        Exit;
      Sleep(500);
    end;
end;
