; Inno Setup script for the one-file Budgie installer (BudgieSetup-<version>.exe).
; Built by packaging\build-installer.ps1, which passes the version and the staging folder:
;   ISCC.exe /DAppVersion=0.4.0 /DStage=<folder> packaging\budgie.iss
; The installer is small: it carries the program and scripts, then runs setup-budgie.ps1, which
; downloads the GPU libraries, Ollama and the two models (about 11 GB), pinned and checked by SHA-256.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef Stage
  #define Stage "..\dist\installer-stage"
#endif
#ifndef OutDir
  #define OutDir "..\dist"
#endif
#define PS "{sys}\WindowsPowerShell\v1.0\powershell.exe"
#define Hidden "-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File"

[Setup]
AppId={{6B0E8F43-2D7A-4C59-9E1B-B0D61E5A1F27}
AppName=Budgie
AppVersion={#AppVersion}
AppVerName=Budgie {#AppVersion}
AppPublisher=austrooper
AppPublisherURL=https://github.com/austrooper/Budgie
AppSupportURL=https://github.com/austrooper/Budgie/issues
AppUpdatesURL=https://github.com/austrooper/Budgie/releases/latest
DefaultDirName={localappdata}\Programs\Budgie
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19041
OutputDir={#OutDir}
OutputBaseFilename=BudgieSetup-{#AppVersion}
SetupIconFile={#Stage}\budgie.ico
UninstallDisplayIcon={app}\budgie.ico
UninstallDisplayName=Budgie
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=no

[Tasks]
Name: "startup"; Description: "Start Budgie when I sign in"; GroupDescription: "Shortcuts:"
Name: "desktopicon"; Description: "Desktop shortcuts for Budgie and Budgie - Stop (game mode)"; GroupDescription: "Shortcuts:"

[Files]
Source: "{#Stage}\*"; DestDir: "{app}"; Excludes: "runtime\*"; Flags: recursesubdirs ignoreversion
; Settings, profile and vocabulary are the person's own once installed: an update never overwrites them.
Source: "{#Stage}\runtime\*"; DestDir: "{app}\runtime"; Flags: recursesubdirs onlyifdoesntexist

[Icons]
Name: "{userprograms}\Budgie"; Filename: "{#PS}"; Parameters: "{#Hidden} ""{app}\start-budgie.ps1"""; WorkingDir: "{app}"; IconFilename: "{app}\budgie.ico"; Comment: "Budgie push-to-talk dictation"; Flags: runminimized
Name: "{userprograms}\Budgie - Stop (game mode)"; Filename: "{#PS}"; Parameters: "{#Hidden} ""{app}\stop-budgie.ps1"""; WorkingDir: "{app}"; IconFilename: "{app}\budgie.ico"; Comment: "Stop Budgie and free its graphics memory"; Flags: runminimized
Name: "{userprograms}\Budgie - Finish setup"; Filename: "{#PS}"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\setup-budgie.ps1"""; WorkingDir: "{app}"; IconFilename: "{app}\budgie.ico"; Comment: "Download or repair Budgie's GPU libraries and models"
Name: "{userstartup}\Budgie"; Filename: "{#PS}"; Parameters: "{#Hidden} ""{app}\start-budgie.ps1"""; WorkingDir: "{app}"; IconFilename: "{app}\budgie.ico"; Comment: "Budgie push-to-talk dictation"; Flags: runminimized; Tasks: startup
Name: "{userdesktop}\Budgie"; Filename: "{#PS}"; Parameters: "{#Hidden} ""{app}\start-budgie.ps1"""; WorkingDir: "{app}"; IconFilename: "{app}\budgie.ico"; Comment: "Budgie push-to-talk dictation"; Flags: runminimized; Tasks: desktopicon
Name: "{userdesktop}\Budgie - Stop (game mode)"; Filename: "{#PS}"; Parameters: "{#Hidden} ""{app}\stop-budgie.ps1"""; WorkingDir: "{app}"; IconFilename: "{app}\budgie.ico"; Comment: "Stop Budgie and free its graphics memory"; Flags: runminimized; Tasks: desktopicon

[Run]
Filename: "{#PS}"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\setup-budgie.ps1"""; WorkingDir: "{app}"; StatusMsg: "Downloading the GPU libraries and models (about 11 GB). A window shows the progress..."; Flags: waituntilterminated skipifsilent
Filename: "{#PS}"; Parameters: "{#Hidden} ""{app}\start-budgie.ps1"""; WorkingDir: "{app}"; Description: "Start Budgie now"; Flags: postinstall nowait runminimized skipifsilent

[UninstallRun]
Filename: "{#PS}"; Parameters: "{#Hidden} ""{app}\stop-budgie.ps1"""; WorkingDir: "{app}"; Flags: runhidden waituntilterminated; RunOnceId: "StopBudgie"

[UninstallDelete]
; Downloaded at install by setup-budgie.ps1, so the uninstaller does not know them by name.
Type: filesandordirs; Name: "{app}\runtime\.venv"
Type: filesandordirs; Name: "{app}\runtime\models"
Type: files; Name: "{app}\runtime\components.txt"
Type: filesandordirs; Name: "{app}\ollama"
Type: filesandordirs; Name: "{app}\ollama-models"
Type: filesandordirs; Name: "{app}\licenses"
Type: filesandordirs; Name: "{app}\downloads"

[Code]
// An update replaces the program while Budgie may be running: stop this folder's copy first.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Result := '';
  if FileExists(ExpandConstant('{app}\stop-budgie.ps1')) then
    Exec(ExpandConstant('{#PS}'), ExpandConstant('{#Hidden} "{app}\stop-budgie.ps1"'), ExpandConstant('{app}'), SW_HIDE, ewWaitUntilTerminated, Code);
end;
