#define AppId "GiliGili"
#define AppExe "giligili.exe"

[Setup]
AppId={#AppId}
AppName={#APP_NAME}
AppVersion={#APP_VERSION}
DefaultDirName={code:DefaultInstallDirectory}
PrivilegesRequired=lowest
ArchitecturesAllowed={#APP_ARCH}
ArchitecturesInstallIn64BitMode={#APP_ARCH}
WizardStyle=modern windows11
DisableDirPage=no
DisableProgramGroupPage=yes
DisableReadyPage=yes
DisableStartupPrompt=yes
DirExistsWarning=no
SetupIconFile={#APP_ICON}
WizardSmallImageFile={#APP_WIZARD_ICON}
UninstallDisplayIcon={app}\{#AppExe}
VersionInfoVersion={#WINDOWS_VERSION}
VersionInfoTextVersion={#APP_VERSION}
VersionInfoProductName={#APP_NAME}
VersionInfoProductTextVersion={#APP_VERSION}
VersionInfoDescription={#APP_NAME} Installer
Compression=lzma2/ultra64
SolidCompression=yes
SetupMutex={#AppId}Setup
RestartApplications=no
ChangesEnvironment=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "zh_cn"; MessagesFile: "languages\zh-CN\ChineseSimplified.isl"

[Messages]
en.SelectTasksLabel2=Choose any additional tasks, then click Install.
zh_cn.SelectTasksLabel2=请选择要执行的附加任务，然后点击“安装”。

[CustomMessages]
en.Terminal=Add gili and giligili to the user PATH before Microsoft Store aliases
zh_cn.Terminal=将 gili 和 giligili 添加到当前用户的 PATH，优先于商店版
en.TerminalConflict=The command directory contains conflicting files or its path contains a semicolon. Change the installation folder or deselect the PATH option.
zh_cn.TerminalConflict=命令目录包含同名文件或路径含分号，请更换安装位置或取消添加到 PATH。
en.TerminalFailed=Could not update the user PATH.
zh_cn.TerminalFailed=无法更新当前用户的 PATH。
en.UpdateDirectoryMissing=The existing {#APP_NAME} installation was not found.
zh_cn.UpdateDirectoryMissing=找不到已安装的 {#APP_NAME}。
en.UpdateWaitFailed=Could not wait for {#APP_NAME} to exit.
zh_cn.UpdateWaitFailed=无法等待 {#APP_NAME} 退出。
en.UpdateWaitTimedOut=Close {#APP_NAME} and try the update again.
zh_cn.UpdateWaitTimedOut=请关闭 {#APP_NAME}，然后重试更新。
en.UpdateLaunchFailed=Could not start the {#APP_NAME} update.
zh_cn.UpdateLaunchFailed=无法启动 {#APP_NAME} 的更新程序。
en.UninstallWaitFailed=Close {#APP_NAME} and try uninstalling again.
zh_cn.UninstallWaitFailed=请关闭 {#APP_NAME}，然后重试卸载。

[Tasks]
Name: "terminal"; Description: "{cm:Terminal}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#APP_DIR}\*"; Excludes: "launcher.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#APP_DIR}\launcher.exe"; DestDir: "{app}\bin"; DestName: "gili.exe"; Flags: ignoreversion uninsneveruninstall; Tasks: terminal; Check: InstallLaunchers
Source: "{#APP_DIR}\launcher.exe"; DestDir: "{app}\bin"; DestName: "giligili.exe"; Flags: ignoreversion uninsneveruninstall; Tasks: terminal; Check: InstallLaunchers

[Icons]
Name: "{userprograms}\{#APP_NAME}"; Filename: "{app}\{#AppExe}"; Parameters: "gui"; WorkingDir: "{app}"
Name: "{userdesktop}\{#APP_NAME}"; Filename: "{app}\{#AppExe}"; Parameters: "gui"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; Parameters: "gui"; WorkingDir: "{app}"; Description: "{cm:LaunchProgram,{#APP_NAME}}"; Flags: nowait postinstall skipifsilent

[Code]
const
  UninstallRoot = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\';
  LegacyUninstallKey = UninstallRoot + '{#AppId}';
  InnoUninstallKey = UninstallRoot + '{#AppId}_is1';
  LegacyUninstaller = 'Uninstall.exe';
  AppExecutable = '{#AppExe}';
  UpdatePidSwitch = '/UPDATEPID=';
  UninstallPidSwitch = '/UNINSTALLPID=';
  LegacyDirSwitch = '/D=';
  DirSwitch = '/DIR=';
  TerminalKey = 'Software\GiliGili\Terminal';
  ClassesKey = 'Software\Classes';
  VideoProgId = '{#AppId}.Video';
  VideoClassKey = ClassesKey + '\' + VideoProgId;
  ProtocolKey = ClassesKey + '\bilibili';
  OpenCommandSuffix = '\shell\open\command';
  SynchronizeAccess = $00100000;
  UpdateWaitTimeout = 45000;
  WaitObjectSignaled = 0;
  ErrorInvalidParameter = 87;
  AssociationChanged = $08000000;
  NotifyIdList = 0;
  ShellExecuteErrorLimit = 32;

var
  SkipLaunchers: Boolean;
  LegacyDirectory: String;
  UpdateDirectory: String;

function OpenProcess(Access: Cardinal; InheritHandle: BOOL; ProcessId: Cardinal): THandle;
  external 'OpenProcess@kernel32.dll stdcall';
function WaitForSingleObject(Handle: THandle; Milliseconds: Cardinal): Cardinal;
  external 'WaitForSingleObject@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): BOOL;
  external 'CloseHandle@kernel32.dll stdcall';
procedure SHChangeNotify(EventId: LongInt; Flags: Cardinal; Item1, Item2: THandle);
  external 'SHChangeNotify@shell32.dll stdcall';
function ShellExecute(Window: THandle; Operation, Filename, Parameters, Directory: String; Show: Integer): THandle;
  external 'ShellExecuteW@shell32.dll stdcall';

function Quoted(const Value: String): String;
begin
  Result := '"' + Value + '"';
end;

function NormalizeInstallDirectory(const Value: String): String;
var
  Drive: String;
  Directory: String;
begin
  Result := '';
  Directory := RemoveBackslashUnlessRoot(Value);
  Drive := ExtractFileDrive(Directory);
  if (Drive = '') or (Length(Directory) <= Length(Drive) + 1) or
    (Directory[Length(Drive) + 1] <> '\') or (Pos('"', Directory) <> 0) or
    (Pos('/', Directory) <> 0) or IsWildcard(Directory) or
    (Copy(Directory, 1, 4) = '\\.\') or
    (Pos(':', Copy(Directory, Length(Drive) + 1, MaxInt)) <> 0) then
    Exit;
  if CompareText(Directory, ExpandFileName(Directory)) = 0 then
    Result := Directory;
end;

function RegisteredDirectory(const Key: String): String;
var
  Value: String;
begin
  Result := '';
  if RegQueryStringValue(HKCU, Key, 'InstallLocation', Value) then
  begin
    Value := NormalizeInstallDirectory(Value);
    if (Value <> '') and FileExists(AddBackslash(Value) + AppExecutable) then
      Result := Value;
  end;
end;

function RegisteredLegacyDirectory: String;
var
  Command: String;
  Directory: String;
begin
  Result := '';
  Directory := RegisteredDirectory(LegacyUninstallKey);
  if (Directory <> '') and
    RegQueryStringValue(HKCU, LegacyUninstallKey, 'UninstallString', Command) and
    (CompareText(Command, Quoted(AddBackslash(Directory) + LegacyUninstaller)) = 0) then
    Result := Directory;
end;

function DefaultInstallDirectory(Param: String): String;
begin
  Result := LegacyDirectory;
  if Result = '' then
    Result := ExpandConstant('{localappdata}\Programs\{#APP_NAME}');
end;

function FindArgument(const Prefix: String; var Value: String): Boolean;
var
  Index: Integer;
  Argument: String;
begin
  for Index := 1 to ParamCount do
  begin
    Argument := ParamStr(Index);
    if CompareText(Copy(Argument, 1, Length(Prefix)), Prefix) = 0 then
    begin
      Value := Copy(Argument, Length(Prefix) + 1, MaxInt);
      Result := True;
      Exit;
    end;
  end;
  Result := False;
end;

function ReadLegacyDirectoryArgument: String;
var
  Tail: String;
  Split: Integer;
begin
  Result := '';
  Tail := GetCmdTail;
  Split := Pos(' ' + LegacyDirSwitch, Uppercase(Tail));
  if Split > 0 then
    Result := NormalizeInstallDirectory(TrimRight(Copy(Tail, Split + 1 + Length(LegacyDirSwitch), MaxInt)));
end;

function WaitForApplicationExit(Pid: Cardinal; FailedMessage, TimeoutMessage: String): String;
var
  Process: THandle;
  WaitResult: Cardinal;
begin
  Result := '';
  Process := OpenProcess(SynchronizeAccess, False, Pid);
  if Process = 0 then
  begin
    if DLLGetLastError <> ErrorInvalidParameter then
      Result := FailedMessage;
    Exit;
  end;
  try
    WaitResult := WaitForSingleObject(Process, UpdateWaitTimeout);
  finally
    CloseHandle(Process);
  end;
  if WaitResult <> WaitObjectSignaled then
    Result := TimeoutMessage;
end;

function InitializeSetup: Boolean;
var
  PidArgument: String;
  DirectoryArgument: String;
  Pid: Int64;
  Failure: String;
begin
  LegacyDirectory := RegisteredLegacyDirectory;
  Result := not FindArgument(UpdatePidSwitch, PidArgument);
  if Result then
    Exit;

  Failure := CustomMessage('UpdateDirectoryMissing');
  Pid := StrToInt64Def(PidArgument, 0);
  if (Pid > 0) and (Pid <= $FFFFFFFF) then
  begin
    if FindArgument(LegacyDirSwitch, DirectoryArgument) then
    begin
      if (LegacyDirectory <> '') and
        (CompareText(ReadLegacyDirectoryArgument, LegacyDirectory) = 0) then
      begin
        if ShellExecute(0, 'open', ExpandConstant('{srcexe}'), '/VERYSILENT /NORESTART ' +
          UpdatePidSwitch + IntToStr(Pid) + ' ' + DirSwitch + Quoted(LegacyDirectory),
          '', SW_HIDE) <= ShellExecuteErrorLimit then
          SuppressibleMsgBox(CustomMessage('UpdateLaunchFailed'), mbError, MB_OK, IDOK);
        Exit;
      end;
    end
    else if WizardSilent and FindArgument(DirSwitch, DirectoryArgument) then
    begin
      UpdateDirectory := NormalizeInstallDirectory(DirectoryArgument);
      if (UpdateDirectory <> '') and
        ((CompareText(UpdateDirectory, LegacyDirectory) = 0) or
         (CompareText(UpdateDirectory, RegisteredDirectory(InnoUninstallKey)) = 0)) then
        Failure := WaitForApplicationExit(Cardinal(Pid),
          CustomMessage('UpdateWaitFailed'), CustomMessage('UpdateWaitTimedOut'));
    end;
  end;

  Result := Failure = '';
  if not Result then
    SuppressibleMsgBox(Failure, mbError, MB_OK, IDOK);
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = wpSelectTasks then
    WizardForm.NextButton.Caption := SetupMessage(msgButtonInstall);
end;

function InstallLaunchers: Boolean;
begin
  Result := not SkipLaunchers;
end;

function OwnsLauncher(const Filename: String): Boolean;
var
  Digest: String;
begin
  Result := RegQueryStringValue(HKCU, TerminalKey, 'Digest', Digest) and
    FileExists(Filename) and (GetSHA256OfFile(Filename) = Digest);
end;

function LauncherConflict(const Filename: String): Boolean;
begin
  Result := DirExists(Filename) or (FileExists(Filename) and not OwnsLauncher(Filename));
end;

function ReadPath(var Value: String): Boolean;
begin
  Value := '';
  Result := not RegValueExists(HKCU, 'Environment', 'Path') or
    RegQueryStringValue(HKCU, 'Environment', 'Path', Value);
end;

function PathEntry(const Value, Directory: String; var Offset, Count: Integer): Boolean;
var
  Entry: String;
begin
  Offset := 1;
  while Offset <= Length(Value) do begin
    Count := Pos(';', Copy(Value, Offset, Length(Value)) + ';') - 1;
    Entry := RemoveBackslashUnlessRoot(RemoveQuotes(Trim(Copy(Value, Offset, Count))));
    if CompareText(Entry, Directory) = 0 then begin
      Result := True;
      Exit;
    end;
    Offset := Offset + Count + 1;
  end;
  Result := False;
end;

function RemoveUserPath: Boolean;
var
  Directory, Value: String;
  Offset, Count: Integer;
begin
  Result := True;
  if not RegQueryStringValue(HKCU, TerminalKey, 'AddedPath', Directory) then
    Exit;
  Result := ReadPath(Value);
  if not Result then
    Exit;
  if PathEntry(Value, Directory, Offset, Count) then begin
    if Offset > 1 then
      Delete(Value, Offset - 1, Count + 1)
    else
      Delete(Value, Offset, Count + 1);
    if (Value = '') and RegValueExists(HKCU, TerminalKey, 'CreatedPath') then
      Result := RegDeleteValue(HKCU, 'Environment', 'Path')
    else
      Result := RegWriteExpandStringValue(HKCU, 'Environment', 'Path', Value);
  end;
  if Result then begin
    RegDeleteValue(HKCU, TerminalKey, 'CreatedPath');
    Result := RegDeleteValue(HKCU, TerminalKey, 'AddedPath');
  end;
end;

function StorePathOffset(const Value: String): Integer;
var
  Count: Integer;
begin
  if not (PathEntry(Value, ExpandConstant('{localappdata}\Microsoft\WindowsApps'), Result, Count) or
          PathEntry(Value, '%LOCALAPPDATA%\Microsoft\WindowsApps', Result, Count) or
          PathEntry(Value, '%USERPROFILE%\AppData\Local\Microsoft\WindowsApps', Result, Count)) then
    Result := 0;
end;

function AddUserPath(const Directory: String): Boolean;
var
  Value, Previous: String;
  Offset, Count, StoreOffset: Integer;
begin
  Result := False;
  if not ReadPath(Value) then
    Exit;
  StoreOffset := StorePathOffset(Value);
  if RegQueryStringValue(HKCU, TerminalKey, 'AddedPath', Previous) and
    ((CompareText(Directory, Previous) <> 0) or
     ((StoreOffset > 0) and PathEntry(Value, Directory, Offset, Count) and (Offset > StoreOffset))) then
  begin
    if not RemoveUserPath or not ReadPath(Value) then
      Exit;
    StoreOffset := StorePathOffset(Value);
  end;
  Result := PathEntry(Value, Directory, Offset, Count);
  if Result then
    Exit;
  if StoreOffset > 0 then
    Insert(Directory + ';', Value, StoreOffset)
  else if Value = '' then
    Value := Directory
  else
    Value := Value + ';' + Directory;
  if not RegWriteStringValue(HKCU, TerminalKey, 'AddedPath', Directory) then
    Exit;
  if not RegValueExists(HKCU, 'Environment', 'Path') then
    RegWriteDWordValue(HKCU, TerminalKey, 'CreatedPath', 1);
  Result := RegWriteExpandStringValue(HKCU, 'Environment', 'Path', Value);
  if not Result then begin
    RegDeleteValue(HKCU, TerminalKey, 'CreatedPath');
    RegDeleteValue(HKCU, TerminalKey, 'AddedPath');
  end;
end;

procedure RemoveLaunchers;
var
  Directory: String;
begin
  Directory := ExpandConstant('{app}\bin');
  if OwnsLauncher(Directory + '\gili.exe') then
    DeleteFile(Directory + '\gili.exe');
  if OwnsLauncher(Directory + '\giligili.exe') then
    DeleteFile(Directory + '\giligili.exe');
  if RegValueExists(HKCU, TerminalKey, 'Digest') then begin
    RemoveDir(Directory);
    RegDeleteValue(HKCU, TerminalKey, 'Digest');
  end;
  if not RemoveUserPath then
    Log(CustomMessage('TerminalFailed'));
  RegDeleteKeyIfEmpty(HKCU, TerminalKey);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Directory: String;
begin
  Result := '';
  Directory := AddBackslash(WizardDirValue) + 'bin';
  SkipLaunchers := WizardIsTaskSelected('terminal') and
    ((Pos(';', Directory) > 0) or LauncherConflict(Directory + '\gili.exe') or
     LauncherConflict(Directory + '\giligili.exe'));
  if SkipLaunchers and not WizardSilent then
    Result := CustomMessage('TerminalConflict');
  if (UpdateDirectory <> '') and
    (CompareText(NormalizeInstallDirectory(WizardDirValue), UpdateDirectory) <> 0) then
    Result := CustomMessage('UpdateDirectoryMissing');
end;

procedure RetireLegacyUninstaller(const Directory: String);
var
  LegacyExecutable: String;
begin
  if (LegacyDirectory = '') or
    (CompareText(NormalizeInstallDirectory(Directory), LegacyDirectory) <> 0) or
    (CompareText(RegisteredLegacyDirectory, LegacyDirectory) <> 0) then
    Exit;

  LegacyExecutable := AddBackslash(LegacyDirectory) + LegacyUninstaller;
  if FileExists(LegacyExecutable) and not DeleteFile(LegacyExecutable) then
    Log('Could not delete the previous {#APP_NAME} uninstaller.')
  else if not RegDeleteKeyIncludingSubkeys(HKCU, LegacyUninstallKey) then
    Log('Could not remove the previous {#APP_NAME} uninstall registration.');
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  ErrorCode: Integer;
  Directory: String;
begin
  if CurStep <> ssPostInstall then
    Exit;

  Directory := ExpandConstant('{app}');
  RetireLegacyUninstaller(Directory);
  if not WizardIsTaskSelected('terminal') then
    RemoveLaunchers
  else if not SkipLaunchers then begin
    if not RegWriteStringValue(HKCU, TerminalKey, 'Digest', GetSHA256OfFile(Directory + '\bin\gili.exe')) or
      not AddUserPath(Directory + '\bin') then
      SuppressibleMsgBox(CustomMessage('TerminalFailed'), mbError, MB_OK, IDOK);
  end;
  if (UpdateDirectory <> '') and
    not Exec(AddBackslash(Directory) + AppExecutable, 'gui', Directory, SW_SHOWNORMAL, ewNoWait, ErrorCode) then
    Log('Could not relaunch {#APP_NAME}: ' + SysErrorMessage(ErrorCode));
end;

function OwnsOpenCommand(const Key, Command: String): Boolean;
var
  RegisteredCommand: String;
begin
  Result := RegQueryStringValue(HKCU, Key + OpenCommandSuffix, '', RegisteredCommand) and
    (CompareText(RegisteredCommand, Command) = 0);
end;

procedure RemoveOpenCommand(const Key: String);
begin
  RegDeleteValue(HKCU, Key + OpenCommandSuffix, '');
  RegDeleteKeyIfEmpty(HKCU, Key + OpenCommandSuffix);
  RegDeleteKeyIfEmpty(HKCU, Key + '\shell\open');
  RegDeleteKeyIfEmpty(HKCU, Key + '\shell');
  RegDeleteValue(HKCU, Key, '');
end;

procedure RemoveAssociations;
var
  AppCommand: String;
  Classes: TArrayOfString;
  Index: Integer;
  Changed: Boolean;
begin
  AppCommand := Quoted(ExpandConstant('{app}\{#AppExe}'));
  Changed := False;
  if OwnsOpenCommand(VideoClassKey, AppCommand + ' --open-file "%1"') then
  begin
    if RegGetSubkeyNames(HKCU, ClassesKey, Classes) then
      for Index := 0 to GetArrayLength(Classes) - 1 do
        if Copy(Classes[Index], 1, 1) = '.' then
          RegDeleteValue(HKCU, ClassesKey + '\' + Classes[Index] + '\OpenWithProgids', VideoProgId);
    RemoveOpenCommand(VideoClassKey);
    RegDeleteValue(HKCU, VideoClassKey, 'FriendlyTypeName');
    RegDeleteKeyIfEmpty(HKCU, VideoClassKey);
    Changed := True;
  end;
  if OwnsOpenCommand(ProtocolKey, AppCommand + ' gui "%1"') or
    OwnsOpenCommand(ProtocolKey, AppCommand + ' "%1"') then
  begin
    RemoveOpenCommand(ProtocolKey);
    RegDeleteValue(HKCU, ProtocolKey, 'URL Protocol');
    RegDeleteKeyIfEmpty(HKCU, ProtocolKey);
    Changed := True;
  end;
  if Changed then
    SHChangeNotify(AssociationChanged, NotifyIdList, 0, 0);
end;

function InitializeUninstall: Boolean;
var
  PidArgument: String;
  Pid: Int64;
  Failure: String;
begin
  Result := True;
  if not FindArgument(UninstallPidSwitch, PidArgument) then
    Exit;

  Failure := CustomMessage('UninstallWaitFailed');
  Pid := StrToInt64Def(PidArgument, 0);
  if (Pid > 0) and (Pid <= $FFFFFFFF) then
    Failure := WaitForApplicationExit(Cardinal(Pid), Failure, Failure);
  Result := Failure = '';
  if not Result then
    SuppressibleMsgBox(Failure, mbError, MB_OK, IDOK);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    RemoveLaunchers;
  if CurUninstallStep = usPostUninstall then
    RemoveAssociations;
end;
