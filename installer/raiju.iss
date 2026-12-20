; Makes the setup file for Windows. Run build.ps1 beside it, which also builds Raiju.
; It installs for one user, so it never asks for an administrator.

#ifndef Name
  #define Name "Raiju"
  #define Id "B7B0B6C4-5E0B-4C0E-9B5B-6B1D1F6A7E21"
#endif
#define Exe "..\target\release\raiju.exe"
#define Version GetVersionNumbersString(Exe)
#define Short Copy(Version, 1, RPos(".", Version) - 1)
#define Classes "Software\Classes"

[Setup]
AppId={{{#Id}}
AppName={#Name}
AppVersion={#Short}
AppVerName={#Name} {#Short}
AppPublisher=Savjeet Singh
AppPublisherURL=https://github.com/SavjeetSingh/raiju
VersionInfoVersion={#Version}
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\{#Name}
DisableDirPage=auto
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
; Raiju holds this while it is open. Setup then asks the user to close it, and never closes
; it by itself, because there may be unsaved text.
AppMutex=RaijuIsOpen
CloseApplications=no
ChangesAssociations=yes
SetupIconFile=..\assets\raiju.ico
UninstallDisplayIcon={app}\raiju.exe
UninstallDisplayName={#Name}
OutputDir=..\target\installer
OutputBaseFilename={#Name}-{#Short}-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: menu; Description: "Add “Open with {#Name}” when you right-click a file or folder"
Name: desktop; Description: "Put an icon on the desktop"; Flags: unchecked

[Files]
Source: "{#Exe}"; DestDir: "{app}"; Flags: ignoreversion
; The font for code is inside raiju.exe, and its licence has to come along.
Source: "..\assets\fonts\OFL.txt"; DestDir: "{app}"; DestName: "JetBrains Mono licence.txt"; Flags: ignoreversion

[InstallDelete]
; From before there was a setup file. The icon is inside raiju.exe now.
Type: files; Name: "{app}\raiju.ico"

[Icons]
Name: "{userprograms}\{#Name}"; Filename: "{app}\raiju.exe"; WorkingDir: "{%USERPROFILE}"
Name: "{userdesktop}\{#Name}"; Filename: "{app}\raiju.exe"; WorkingDir: "{%USERPROFILE}"; Tasks: desktop

[Registry]
#define Menu(str Where, str What) \
  "Root: HKCU; Subkey: """ + Classes + "\" + Where + "\shell\" + Name + """; ValueType: string; ValueData: ""Open with " + Name + """; Tasks: menu; Flags: uninsdeletekey" + NewLine + \
  "Root: HKCU; Subkey: """ + Classes + "\" + Where + "\shell\" + Name + """; ValueType: string; ValueName: ""Icon""; ValueData: ""{app}\raiju.exe""; Tasks: menu" + NewLine + \
  "Root: HKCU; Subkey: """ + Classes + "\" + Where + "\shell\" + Name + "\command""; ValueType: string; ValueData: """"""{app}\raiju.exe"""" """"" + What + """"""" ; Tasks: menu"
{#Menu("*", "%1")}
{#Menu("Directory", "%1")}
; The empty space inside a folder. The dot keeps the last \ of C:\ away from the quote.
{#Menu("Directory\Background", "%V\.")}

; Offers Raiju in Windows' own “Open with” list. What opens a file by default stays the same.
Root: HKCU; Subkey: "{#Classes}\{#Name}.File"; ValueType: string; ValueData: "Text file"; Flags: uninsdeletekey
Root: HKCU; Subkey: "{#Classes}\{#Name}.File\shell\open"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "{#Name}"
Root: HKCU; Subkey: "{#Classes}\{#Name}.File\shell\open\command"; ValueType: string; ValueData: """{app}\raiju.exe"" ""%1"""
#define Offer(str Ending) \
  "Root: HKCU; Subkey: """ + Classes + "\." + Ending + "\OpenWithProgids""; ValueType: string; ValueName: """ + Name + ".File""; ValueData: """"; Flags: uninsdeletevalue"
#dim Endings[26] {"txt", "md", "rs", "toml", "json", "js", "jsx", "ts", "tsx", "py", "go", "c", "h", "cpp", "hpp", "cs", "java", "html", "css", "xml", "yaml", "yml", "ini", "log", "sh", "sql"}
#define I
#sub OfferOne
{#Offer(Endings[I])}
#endsub
#for {I = 0; I < 26; I++} OfferOne

[Run]
Filename: "{app}\raiju.exe"; WorkingDir: "{%USERPROFILE}"; Description: "Open {#Name}"; Flags: postinstall nowait skipifsilent
