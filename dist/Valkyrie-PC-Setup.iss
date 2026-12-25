; Inno Setup 6 Script para Valkyrie-PC (Instalador .exe profesional)
; Compilar con: iscc "Valkyrie-PC-Setup.iss"

#define MyAppName "Valkyrie-PC"
#define MyAppVersion "10.5.0"
#define MyAppPublisher "Valkyrie Software"
#define MyAppExeName "valkyrie_studio.exe"

[Setup]
AppId={{9A6E7B42-8C21-4E53-9F02-VALKYRIEPC83}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
PrivilegesRequired=admin
OutputDir=.\output
OutputBaseFilename=Valkyrie-PC-Setup-v{#MyAppVersion}
SetupIconFile=..\ui\valkyrie_pc.ico
UninstallDisplayIcon={app}\ui\valkyrie_pc.ico
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

[Languages]
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "portuguese"; MessagesFile: "compiler:Languages\Portuguese.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "..\valkyrie_studio.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\ui\index.html"; DestDir: "{app}\ui"; Flags: ignoreversion
Source: "..\ui\styles.css"; DestDir: "{app}\ui"; Flags: ignoreversion
Source: "..\ui\app.js"; DestDir: "{app}\ui"; Flags: ignoreversion
Source: "..\ui\valkyrie_logo.png"; DestDir: "{app}\ui"; Flags: ignoreversion
Source: "..\ui\valkyrie_pc.ico"; DestDir: "{app}\ui"; Flags: ignoreversion
Source: "..\ui\icons\*.svg"; DestDir: "{app}\ui\icons"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\ui\valkyrie_pc.ico"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\ui\valkyrie_pc.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent runascurrentuser
