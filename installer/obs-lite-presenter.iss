[Setup]
AppName=OBS Lite Presenter
AppVersion=0.1.0
AppPublisher=OBS Lite Presenter
DefaultDirName={localappdata}\Programs\OBS-Lite-Presenter
DefaultGroupName=OBS Lite Presenter
OutputDir=..\dist
OutputBaseFilename=OBS-Lite-Presenter-InnoSetup
Compression=lzma2/ultra64
SolidCompression=yes
PrivilegesRequired=lowest
SetupIconFile=..\assets\logo.ico

[Files]
Source: "..\target\release\obs-lite-presenter.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\OBS Lite Presenter"; Filename: "{app}\obs-lite-presenter.exe"
Name: "{autodesktop}\OBS Lite Presenter"; Filename: "{app}\obs-lite-presenter.exe"

[Run]
Filename: "{app}\obs-lite-presenter.exe"; Description: "Jalankan OBS Lite Presenter"; Flags: nowait postinstall skipifsilent
