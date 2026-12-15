$ErrorActionPreference = "Stop"

$AppName = "OBS Lite Presenter"
$ExeName = "obs-lite-presenter.exe"
$InstallDir = Join-Path $env:LOCALAPPDATA "Programs\OBS-Lite-Presenter"
$SourceExe = Join-Path $PSScriptRoot $ExeName

if (-not (Test-Path $SourceExe)) {
    Write-Host "ERROR: $ExeName tidak ditemukan di $PSScriptRoot" -ForegroundColor Red
    exit 1
}

Write-Host "Menginstal $AppName ke $InstallDir ..." -ForegroundColor Cyan
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
Copy-Item -Path $SourceExe -Destination (Join-Path $InstallDir $ExeName) -Force

# Create uninstaller script
$UninstallScript = @"
`$ErrorActionPreference = "SilentlyContinue"
Remove-Item -Path "`$env:USERPROFILE\Desktop\OBS Lite Presenter.lnk" -Force
Remove-Item -Path "`$env:APPDATA\Microsoft\Windows\Start Menu\Programs\OBS Lite Presenter.lnk" -Force
Remove-Item -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\OBSLitePresenter" -Recurse -Force
Remove-Item -Path "$InstallDir" -Recurse -Force
Write-Host "OBS Lite Presenter berhasil dihapus."
"@
Set-Content -Path (Join-Path $InstallDir "uninstall.ps1") -Value $UninstallScript -Encoding UTF8

# Create Desktop & Start Menu shortcuts
$WshShell = New-Object -ComObject WScript.Shell
$TargetExe = Join-Path $InstallDir $ExeName

$DesktopShortcut = $WshShell.CreateShortcut((Join-Path $env:USERPROFILE "Desktop\OBS Lite Presenter.lnk"))
$DesktopShortcut.TargetPath = $TargetExe
$DesktopShortcut.WorkingDirectory = $InstallDir
$DesktopShortcut.Description = "Rekam Layar dan Tampilkan Wajah Pemateri"
$DesktopShortcut.Save()

$StartMenuShortcut = $WshShell.CreateShortcut((Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\OBS Lite Presenter.lnk"))
$StartMenuShortcut.TargetPath = $TargetExe
$StartMenuShortcut.WorkingDirectory = $InstallDir
$StartMenuShortcut.Description = "Rekam Layar dan Tampilkan Wajah Pemateri"
$StartMenuShortcut.Save()

# Register Add/Remove Programs (HKCU - no admin required)
$RegPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\OBSLitePresenter"
New-Item -Path $RegPath -Force | Out-Null
Set-ItemProperty -Path $RegPath -Name "DisplayName" -Value $AppName
Set-ItemProperty -Path $RegPath -Name "DisplayVersion" -Value "0.1.0"
Set-ItemProperty -Path $RegPath -Name "Publisher" -Value "OBS Lite Presenter"
Set-ItemProperty -Path $RegPath -Name "InstallLocation" -Value $InstallDir
Set-ItemProperty -Path $RegPath -Name "DisplayIcon" -Value $TargetExe
Set-ItemProperty -Path $RegPath -Name "UninstallString" -Value "powershell.exe -ExecutionPolicy Bypass -File `"$InstallDir\uninstall.ps1`""
Set-ItemProperty -Path $RegPath -Name "NoModify" -Value 1 -Type DWord
Set-ItemProperty -Path $RegPath -Name "NoRepair" -Value 1 -Type DWord

Write-Host "$AppName berhasil diinstal!" -ForegroundColor Green
Start-Process -FilePath $TargetExe
