$ErrorActionPreference = "Stop"

$ProjectDir = $PSScriptRoot
$RustBin = "C:\Users\LENOVO\.rustup\toolchains\stable-x86_64-pc-windows-msvc\bin"
if (Test-Path $RustBin) {
    $env:PATH = "$RustBin;$env:PATH"
}

Write-Host "[1/3] Building release binary..." -ForegroundColor Cyan
Push-Location $ProjectDir
cargo build --release
if ($LASTEXITCODE -ne 0) {
    Pop-Location
    exit $LASTEXITCODE
}
Pop-Location

$ReleaseExe = Join-Path $ProjectDir "target\release\obs-lite-presenter.exe"
$DistDir = Join-Path $ProjectDir "dist"
$StageDir = Join-Path $DistDir "stage"
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

Copy-Item -Path $ReleaseExe -Destination (Join-Path $StageDir "obs-lite-presenter.exe") -Force
Copy-Item -Path (Join-Path $ProjectDir "installer\install.ps1") -Destination (Join-Path $StageDir "install.ps1") -Force

$SetupExe = Join-Path $DistDir "OBS-Lite-Presenter-Setup.exe"
$SedPath = Join-Path $DistDir "installer.sed"

Write-Host "[2/3] Generating IExpress installer..." -ForegroundColor Cyan
$SedContent = @"
[Version]
Class=IEXPRESS
SEDVersion=3
[Options]
PackagePurpose=InstallApp
ShowInstallProgramWindow=1
HideExtractAnimation=0
UseLongFileName=1
InsideCompressed=0
CAB_FixedSize=0
CAB_ResvCodeSigning=0
RebootMode=N
InstallPrompt=Apakah Anda ingin menginstal OBS Lite Presenter?
DisplayLicense=
FinishMessage=OBS Lite Presenter berhasil diinstal!
TargetName=$SetupExe
FriendlyName=OBS Lite Presenter Setup
AppLaunched=powershell.exe -ExecutionPolicy Bypass -File install.ps1
PostInstallCmd=<None>
AdminQuietInstCmd=
UserQuietInstCmd=
SourceFiles=SourceFiles
[Strings]
FILE0="obs-lite-presenter.exe"
FILE1="install.ps1"
[SourceFiles]
SourceFiles0=$StageDir
[SourceFiles0]
%FILE0%=
%FILE1%=
"@

Set-Content -Path $SedPath -Value $SedContent -Encoding ASCII

iexpress.exe /N $SedPath
if ($LASTEXITCODE -ne 0) {
    Write-Host "IExpress gagal dengan kode $LASTEXITCODE" -ForegroundColor Red
    exit $LASTEXITCODE
}

Write-Host "[3/3] Installer selesai dibuat: $SetupExe" -ForegroundColor Green
