; cargo build --release --locked
; ISCC.exe installer\DynamicIsland.iss

#define AppName        "DynamicIsland"

; Cargo.toml → build.rs → VERSIONINFO → имя установщика.
#define PublishedExe   SourcePath + "..\target\release\DynamicIsland.exe"
#define AppVersion     GetStringFileInfo(PublishedExe, "ProductVersion")

#define AppPublisher   "FSDITM"
#define AppUrl         "https://github.com/FSDITM/DynamicIsland"
#define AppExe         "DynamicIsland.exe"

[Setup]
AppId={{8F3A6C1E-4B77-4B1E-9E24-5A1D0C7E9B42}
; Предлагаем штатно закрыть приложение, чтобы оно сохранило заметки.
AppMutex=Local\DynamicIsland.SingleInstance
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL={#AppUrl}
AppSupportURL={#AppUrl}/issues
AppUpdatesURL={#AppUrl}/releases
VersionInfoVersion={#AppVersion}

DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
DisableDirPage=no
AllowNoIcons=yes

; Без прав администратора: ставим в профиль пользователя.
PrivilegesRequired=lowest

OutputDir=..\dist
OutputBaseFilename=DynamicIsland-{#AppVersion}-setup
SetupIconFile=..\src\DynamicIsland.App\Resources\AppIcon.ico
UninstallDisplayIcon={app}\{#AppExe}
WizardStyle=modern

Compression=lzma2/max
SolidCompression=yes
LZMANumBlockThreads=4

ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

; Островок рисуется через DirectComposition и Direct3D 12.
MinVersion=10.0.19041

[Languages]
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "startup"; Description: "{cm:AutoStartDescription}"; GroupDescription: "{cm:AdditionalOptions}"; Flags: unchecked; Check: IsFreshInstall
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalOptions}"; Flags: unchecked

[CustomMessages]
russian.AutoStartDescription=Запускать при входе в систему
russian.AdditionalOptions=Дополнительно:
russian.CreateDesktopIcon=Создать ярлык на рабочем столе
russian.LaunchApp=Запустить {#AppName}
english.AutoStartDescription=Start when I sign in
english.AdditionalOptions=Additional options:
english.CreateDesktopIcon=Create a desktop shortcut
english.LaunchApp=Launch {#AppName}

[Files]
Source: "{#PublishedExe}"; DestDir: "{app}"; Flags: replacesameversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\src\DynamicIsland.App\Resources\Fonts\Rubik-OFL.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{group}\{cm:UninstallProgram,{#AppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Registry]
; При обновлении оставляем выбор, сделанный в настройках острова.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; \
    ValueType: string; ValueName: "{#AppName}"; ValueData: """{app}\{#AppExe}"""; \
    Tasks: startup

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchApp}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
; Вернуть системные баннеры уведомлений, которые остров прятал.
Filename: "{app}\{#AppExe}"; Parameters: "--restore-notifications"; Flags: runhidden; RunOnceId: "RestoreBanners"

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';

function IsFreshInstall: Boolean;
begin
  Result := not RegKeyExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{8F3A6C1E-4B77-4B1E-9E24-5A1D0C7E9B42}_is1');
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Value: String;
begin
  if CurUninstallStep = usUninstall then
    if RegQueryStringValue(HKCU, RunKey, '{#AppName}', Value) then
      if CompareText(RemoveQuotes(Value), ExpandConstant('{app}\{#AppExe}')) = 0 then
        RegDeleteValue(HKCU, RunKey, '{#AppName}');
end;
