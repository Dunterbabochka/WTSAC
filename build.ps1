param([string]$Name = 'WTSAC')
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot

python -m pip install -r requirements.txt
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
python -m pip install 'PyInstaller==6.21.0'
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

try {
    $env:WTSAC_EXE_NAME = $Name
    python -m PyInstaller --noconfirm --clean WTSAC.spec
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    Remove-Item Env:\WTSAC_EXE_NAME -ErrorAction SilentlyContinue
}

Write-Host "Готово: $PSScriptRoot\dist\$Name.exe"
