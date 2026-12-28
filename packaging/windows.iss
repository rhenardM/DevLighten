; Built by scripts/make-windows.ps1. Installs for the current user, without administrator rights.
[Setup]
AppId={{6B1F6C1E-5C0B-4B0E-9A53-1F1B7C1C6E42}
AppName=DevLighten
AppVersion={#Version}
AppPublisher=The DevLighten contributors
DefaultDirName={autopf}\DevLighten
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
LicenseFile=..\LICENSE
SetupIconFile=..\gui\assets\icon.ico
UninstallDisplayIcon={app}\icon.ico
OutputDir=..\dist
OutputBaseFilename=devlighten-{#Version}-windows-x64-setup
ChangesEnvironment=yes
WizardStyle=modern

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"

[CustomMessages]
en.AddPath=Make the "devlighten" command available in terminals
fr.AddPath=Rendre la commande « devlighten » disponible dans les terminaux

[Tasks]
Name: "path"; Description: "{cm:AddPath}"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "..\target\release\devlighten.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\devlighten-gui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\gui\assets\icon.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\DevLighten"; Filename: "{app}\devlighten-gui.exe"; IconFilename: "{app}\icon.ico"
Name: "{autodesktop}\DevLighten"; Filename: "{app}\devlighten-gui.exe"; IconFilename: "{app}\icon.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\devlighten-gui.exe"; Description: "{cm:LaunchProgram,DevLighten}"; Flags: nowait postinstall skipifsilent

[Code]
function WithoutApp(Path: String): String;
begin
  Result := ';' + Path + ';';
  StringChangeEx(Result, ';' + ExpandConstant('{app}') + ';', ';', True);
  while (Length(Result) > 0) and (Result[1] = ';') do Delete(Result, 1, 1);
  while (Length(Result) > 0) and (Result[Length(Result)] = ';') do Delete(Result, Length(Result), 1);
end;

procedure UpdatePath(Add: Boolean);
var
  Path: String;
begin
  if not RegQueryStringValue(HKCU, 'Environment', 'Path', Path) then Path := '';
  Path := WithoutApp(Path);
  if Add then begin
    if Path <> '' then Path := Path + ';';
    Path := Path + ExpandConstant('{app}');
  end;
  RegWriteExpandStringValue(HKCU, 'Environment', 'Path', Path);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('path') then UpdatePath(True);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then UpdatePath(False);
end;
