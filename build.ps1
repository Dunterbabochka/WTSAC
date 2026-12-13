param(
    [ValidatePattern('^[\w.-]+$')][string]$Name = 'WTSAC',
    [switch]$Test
)
$ErrorActionPreference = 'Stop'
Push-Location -LiteralPath $PSScriptRoot
try {
    . "$PSScriptRoot\rust-env.ps1"
    if ($Test) {
        cargo test --release --locked
        if ($LASTEXITCODE -ne 0) { throw 'Tests failed' }
    }

    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw 'Rust build failed' }
    $binary = Join-Path $PSScriptRoot 'target\release\wtsac.exe'
    & $binary --self-test | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "Self-test failed: $LASTEXITCODE" }

    New-Item -ItemType Directory -Force -Path 'dist' | Out-Null
    Copy-Item -LiteralPath 'vendor\DirectXTex-LICENSE.txt' -Destination 'dist' -Force
    Copy-Item -LiteralPath $binary -Destination "dist\$Name.exe" -Force
    Write-Host "Built $PSScriptRoot\dist\$Name.exe"
} finally {
    Pop-Location
}
