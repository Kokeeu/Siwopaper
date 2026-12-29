; Siwopaper — Instalador oficial para Windows (x64)
; Compilado automáticamente por GitHub Actions (Inno Setup 6)

#ifndef MyAppVersion
  #define MyAppVersion "0.1.0"
#endif
#ifndef MyAppNumericVersion
  #define MyAppNumericVersion "0.1.0.0"
#endif
#ifndef MyAppTag
  #define MyAppTag "v" + MyAppVersion
#endif
#ifndef MySourceDir
  #define MySourceDir "..\target\release"
#endif
#ifndef MyOutputDir
  #define MyOutputDir "..\dist"
#endif
#ifndef MyOutputBaseFilename
  #define MyOutputBaseFilename "Siwopaper-" + MyAppTag + "-windows-x64-setup"
#endif

[Setup]
AppId={{8E9A7B2C-4D31-4F6E-9B05-2A7C5E1F8D90}
AppName=Siwopaper
AppVersion={#MyAppVersion}
AppVerName=Siwopaper {#MyAppVersion}
AppPublisher=Kokeeu
AppPublisherURL=https://github.com/Kokeeu/Siwopaper
AppSupportURL=https://github.com/Kokeeu/Siwopaper/issues
AppUpdatesURL=https://github.com/Kokeeu/Siwopaper/releases
DefaultDirName={autopf}\Siwopaper
DefaultGroupName=Siwopaper
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\siwopaper-ui.exe
UninstallDisplayName=Siwopaper
SetupIconFile=..\crates\siwopaper-ui\icons\icon.ico
OutputDir={#MyOutputDir}
OutputBaseFilename={#MyOutputBaseFilename}
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ChangesEnvironment=yes
CloseApplications=yes
CloseApplicationsFilter=siwopaper-ui.exe,siwopaper.exe,siwopaper-ctl.exe
RestartApplications=no
MinVersion=10.0.17763
VersionInfoVersion={#MyAppNumericVersion}
VersionInfoProductName=Siwopaper
VersionInfoDescription=Instalador de Siwopaper — Motor de fondos animados para Windows

[Languages]
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
spanish.TaskDesktop=Crear un acceso directo en el Escritorio
english.TaskDesktop=Create a Desktop shortcut
spanish.TaskAutostart=Iniciar Siwopaper automáticamente con Windows
english.TaskAutostart=Start Siwopaper automatically with Windows
spanish.TaskAddPath=Añadir siwopaper-ctl al PATH del usuario (control desde terminal)
english.TaskAddPath=Add siwopaper-ctl to user PATH (CLI control from terminal)
spanish.TaskGroupExtra=Opciones adicionales:
english.TaskGroupExtra=Additional options:
spanish.LaunchApp=Abrir Siwopaper al finalizar
english.LaunchApp=Launch Siwopaper
spanish.WebView2Missing=Siwopaper necesita Microsoft Edge WebView2 Runtime para mostrar su interfaz gráfica. ¿Deseas descargarlo e instalarlo ahora?
english.WebView2Missing=Siwopaper requires Microsoft Edge WebView2 Runtime to display its user interface. Do you want to download and install it now?
spanish.WebView2DownloadError=No se pudo descargar Microsoft Edge WebView2 Runtime automáticamente. Si la interfaz no abre, instala WebView2 Runtime desde el sitio oficial de Microsoft.
english.WebView2DownloadError=Could not automatically download Microsoft Edge WebView2 Runtime. If the UI does not open, please install WebView2 Runtime from Microsoft.
spanish.RemoveUserData=¿Deseas eliminar también la configuración y biblioteca guardada de Siwopaper en AppData?
english.RemoveUserData=Do you also want to delete saved Siwopaper settings and library data in AppData?

[Tasks]
Name: "desktopicon"; Description: "{cm:TaskDesktop}"; GroupDescription: "{cm:TaskGroupExtra}"
Name: "autostart"; Description: "{cm:TaskAutostart}"; GroupDescription: "{cm:TaskGroupExtra}"; Flags: unchecked
Name: "addtopath"; Description: "{cm:TaskAddPath}"; GroupDescription: "{cm:TaskGroupExtra}"; Flags: unchecked

[Files]
Source: "{#MySourceDir}\siwopaper-ui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MySourceDir}\siwopaper.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MySourceDir}\siwopaper-ctl.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\shaders\*.hlsl"; DestDir: "{app}\shaders"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Siwopaper"; Filename: "{app}\siwopaper-ui.exe"; WorkingDir: "{app}"
Name: "{autodesktop}\Siwopaper"; Filename: "{app}\siwopaper-ui.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Registry]
; Coincide con crates/siwopaper-core/src/autostart.rs
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Siwopaper"; ValueData: """{app}\siwopaper.exe"""; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\siwopaper-ui.exe"; Description: "{cm:LaunchApp}"; Flags: nowait postinstall skipifsilent

[Code]
function NormalizePathEntry(const S: String): String;
begin
  Result := LowerCase(RemoveBackslashUnlessRoot(Trim(S)));
end;

procedure StopRunningSiwopaper();
var
  CtlPath: String;
  ResultCode: Integer;
begin
  CtlPath := ExpandConstant('{app}\siwopaper-ctl.exe');
  if FileExists(CtlPath) then
  begin
    Exec(CtlPath, 'stop', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
    Sleep(350);
  end;

  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM siwopaper.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM siwopaper-ui.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Sleep(250);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopRunningSiwopaper();
  Result := '';
end;

function InitializeUninstall(): Boolean;
begin
  StopRunningSiwopaper();
  Result := True;
end;

function IsWebView2Installed(): Boolean;
var
  Version: String;
begin
  Result := False;
  if RegQueryStringValue(
       HKEY_LOCAL_MACHINE,
       'SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}',
       'pv',
       Version
     ) and (Version <> '') and (Version <> '0.0.0.0') then
  begin
    Result := True;
    Exit;
  end;

  if RegQueryStringValue(
       HKEY_LOCAL_MACHINE,
       'SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}',
       'pv',
       Version
     ) and (Version <> '') and (Version <> '0.0.0.0') then
  begin
    Result := True;
    Exit;
  end;

  if RegQueryStringValue(
       HKEY_CURRENT_USER,
       'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}',
       'pv',
       Version
     ) and (Version <> '') and (Version <> '0.0.0.0') then
  begin
    Result := True;
    Exit;
  end;
end;

procedure EnsureWebView2Runtime();
var
  InstallerPath: String;
  ResultCode: Integer;
begin
  if IsWebView2Installed() then
    Exit;

  if (not WizardSilent()) and
     (SuppressibleMsgBox(CustomMessage('WebView2Missing'), mbConfirmation, MB_YESNO, IDYES) <> IDYES) then
    Exit;

  try
    DownloadTemporaryFile(
      'https://go.microsoft.com/fwlink/p/?LinkId=2124703',
      'MicrosoftEdgeWebview2Setup.exe',
      '',
      nil
    );
    InstallerPath := ExpandConstant('{tmp}\MicrosoftEdgeWebview2Setup.exe');
    if FileExists(InstallerPath) then
    begin
      Exec(InstallerPath, '/silent /install', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
    end;
  except
    if not WizardSilent() then
    begin
      SuppressibleMsgBox(CustomMessage('WebView2DownloadError'), mbInformation, MB_OK, IDOK);
    end;
  end;
end;

procedure AddDirToUserPath(const DirPath: String);
var
  CurrentPath, Remaining, Entry, TargetNorm: String;
  SepPos: Integer;
begin
  TargetNorm := NormalizePathEntry(DirPath);
  if TargetNorm = '' then
    Exit;

  CurrentPath := '';
  RegQueryStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', CurrentPath);

  Remaining := CurrentPath;
  while Remaining <> '' do
  begin
    SepPos := Pos(';', Remaining);
    if SepPos > 0 then
    begin
      Entry := Copy(Remaining, 1, SepPos - 1);
      Remaining := Copy(Remaining, SepPos + 1, Length(Remaining) - SepPos);
    end
    else
    begin
      Entry := Remaining;
      Remaining := '';
    end;

    if NormalizePathEntry(Entry) = TargetNorm then
      Exit;
  end;

  if (CurrentPath <> '') and (Copy(CurrentPath, Length(CurrentPath), 1) <> ';') then
    CurrentPath := CurrentPath + ';';
  CurrentPath := CurrentPath + DirPath;

  RegWriteExpandStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', CurrentPath);
end;

procedure RemoveDirFromUserPath(const DirPath: String);
var
  CurrentPath, Remaining, Entry, NewPath, TargetNorm: String;
  SepPos: Integer;
  Changed: Boolean;
begin
  TargetNorm := NormalizePathEntry(DirPath);
  if TargetNorm = '' then
    Exit;

  if not RegQueryStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', CurrentPath) then
    Exit;

  NewPath := '';
  Changed := False;
  Remaining := CurrentPath;
  while Remaining <> '' do
  begin
    SepPos := Pos(';', Remaining);
    if SepPos > 0 then
    begin
      Entry := Copy(Remaining, 1, SepPos - 1);
      Remaining := Copy(Remaining, SepPos + 1, Length(Remaining) - SepPos);
    end
    else
    begin
      Entry := Remaining;
      Remaining := '';
    end;

    if NormalizePathEntry(Entry) = TargetNorm then
    begin
      Changed := True;
    end
    else if Trim(Entry) <> '' then
    begin
      if NewPath <> '' then
        NewPath := NewPath + ';';
      NewPath := NewPath + Entry;
    end;
  end;

  if Changed then
  begin
    RegWriteExpandStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', NewPath);
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
  begin
    if WizardIsTaskSelected('addtopath') then
      AddDirToUserPath(ExpandConstant('{app}'));
    EnsureWebView2Runtime();
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  DataDir: String;
begin
  if CurUninstallStep = usUninstall then
  begin
    RegDeleteValue(HKEY_CURRENT_USER, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Siwopaper');
  end
  else if CurUninstallStep = usPostUninstall then
  begin
    RemoveDirFromUserPath(ExpandConstant('{app}'));
    DataDir := ExpandConstant('{userappdata}\Siwopaper');
    if (not UninstallSilent()) and DirExists(DataDir) then
    begin
      if SuppressibleMsgBox(CustomMessage('RemoveUserData'), mbConfirmation, MB_YESNO, IDNO) = IDYES then
      begin
        DelTree(DataDir, True, True, True);
      end;
    end;
  end;
end;
