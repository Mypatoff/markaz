; Markaz setup (Inno Setup 6). Built by .github/workflows/release.yml:
;   ISCC.exe /DAppVersion=0.6.0 installer\Markaz.iss
; after `cargo build --release` (it takes target\release\markaz.exe).
;
; - The program goes to Program Files (only administrators can change it).
; - The data (database, backups, log) stays in C:\ProgramData\Markaz, which every Windows user of
;   the PC may change; uninstalling keeps it.
; - Phones reach the program over the Wi-Fi: the firewall lets them in on the "Private" network
;   profile only (set the centre's Wi-Fi to Private in Windows).

#define AppName "Markaz"
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#define Port "8090"

[Setup]
AppId={{6B0D3F7E-2A49-4C1E-9F2B-8E7A51C4D2A3}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppName}
VersionInfoVersion={#AppVersion}
VersionInfoDescription={#AppName} Setup
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
OutputDir=..\dist
OutputBaseFilename=Markaz-Setup
UninstallDisplayName={#AppName}
UninstallDisplayIcon={app}\markaz.exe
SetupIconFile=..\assets\icon.ico
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
; A running Markaz is closed before its files are replaced (an update from the program does this).
CloseApplications=force
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "startup"; Description: "Start Markaz when Windows starts"; GroupDescription: "{cm:AdditionalIcons}"

[Dirs]
Name: "{commonappdata}\{#AppName}"; Permissions: users-modify; Flags: uninsneveruninstall

[Files]
Source: "..\target\release\markaz.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\markaz.exe"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\markaz.exe"; Tasks: desktopicon
Name: "{commonstartup}\{#AppName}"; Filename: "{app}\markaz.exe"; Tasks: startup

[Run]
; Let phones in (TCP {#Port}, Private networks only). The old rule goes first, so an update does not
; add a second one.
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""{#AppName}"""; Flags: runhidden; StatusMsg: "Firewall..."
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""{#AppName}"" dir=in action=allow protocol=TCP localport={#Port} profile=private program=""{app}\markaz.exe"""; Flags: runhidden
; After a normal install the person may start it; after an update from the program it starts by itself.
Filename: "{app}\markaz.exe"; Description: "Start {#AppName} now"; Flags: nowait postinstall skipifsilent runasoriginaluser
Filename: "{app}\markaz.exe"; Flags: nowait runasoriginaluser; Check: WizardSilent

[UninstallRun]
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""{#AppName}"""; Flags: runhidden; RunOnceId: "FirewallRule"
