# Подпись pcbase.exe сертификатом evgen116rus.pfx (osslsigncode).
# Если подпись уже стоит, скрипт ничего не делает.
param([string]$Exe = '')

$root = Split-Path -Parent $MyInvocation.MyCommand.Path
if (-not $Exe) { $Exe = Join-Path $root 'target\x86_64-pc-windows-gnu\release\pcbase.exe' }
$pfx = Join-Path $root 'target\x86_64-pc-windows-gnu\release\evgen116rus.pfx'
if (-not (Test-Path $pfx)) { $pfx = Join-Path $root 'evgen116rus.pfx' }

if (-not (Test-Path $Exe)) { Write-Output "NO EXE: $Exe"; exit 1 }
if (-not (Test-Path $pfx)) { Write-Output "NO PFX: $pfx"; exit 1 }
if (-not (Get-Command osslsigncode -ErrorAction SilentlyContinue)) {
    Write-Output 'NO OSLLSIGNCODE: scoop install osslsigncode'
    exit 1
}

if ((Get-AuthenticodeSignature $Exe).Status -ne 'NotSigned') {
    Write-Output "Already signed: $Exe"
    exit 0
}

$ErrorActionPreference = 'Continue'

# Пароль pfx пустой: PowerShell выбрасывает пустой аргумент -pass "",
# поэтому пароль передаётся через файл (osslsigncode ждёт строку в файле).
$pw = Join-Path $env:TEMP 'pcbase_pfx_password.txt'
Set-Content -LiteralPath $pw -Value "`n" -NoNewline

$tmp = "$Exe.signed.tmp"
$signArgs = @(
    'sign',
    '-pkcs12', $pfx,
    '-readpass', $pw,
    '-n', 'База компьютеров',
    '-i', 'https://github.com/evgen116rus',
    '-ts', 'http://timestamp.digicert.com',
    '-in', $Exe,
    '-out', $tmp
)
& osslsigncode @signArgs 2>$null
$code = $LASTEXITCODE
Remove-Item -LiteralPath $pw -Force -ErrorAction SilentlyContinue

if ($code -ne 0 -or -not (Test-Path $tmp)) {
    Write-Output 'SIGN FAILED'
    if (Test-Path $tmp) { Remove-Item -Force $tmp }
    exit 1
}

Move-Item -Force $tmp $Exe
if ((Get-AuthenticodeSignature $Exe).Status -eq 'NotSigned') {
    Write-Output 'VERIFY FAILED'
    exit 1
}
Write-Output "Signed: $Exe"
