; Rashad Voice installer - one Setup.exe with the NeuTTS Mini 1 model inside.
; Built by GitHub Actions (.github/workflows/build-windows.yml).

#define MyAppName "Rashad Voice"
#define MyAppVersion "0.1.0"
#define MyAppExeName "RashadVoice.exe"

[Setup]
AppId={{7B3E1C2A-9D4F-4A61-B8E2-5C0F6A1D2E34}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher=Rashad
DefaultDirName={localappdata}\Programs\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
; Per-user install: no administrator rights needed.
PrivilegesRequired=lowest
OutputDir=..\dist
OutputBaseFilename=RashadVoice-Setup
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
LicenseFile=..\stage\RashadVoice\licenses\NeuTTS-LICENSE.txt
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"

[Files]
Source: "..\stage\RashadVoice\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "Launch {#MyAppName}"; Flags: nowait postinstall skipifsilent
