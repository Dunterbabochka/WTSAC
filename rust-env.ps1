# Dot-source for local cargo commands. Prefer the project-local GNU toolchain
# if installed. A regular rustup/MSVC installation needs no additional flags.
$localCargo = Join-Path $PSScriptRoot 'build\cargo'
$localRustup = Join-Path $PSScriptRoot 'build\rustup'
if (Test-Path -LiteralPath (Join-Path $localCargo 'bin\cargo.exe')) {
    $env:CARGO_HOME = $localCargo
    $env:RUSTUP_HOME = $localRustup
    $env:PATH = "$localCargo\bin;$env:PATH"
    $sysroot = rustc --print sysroot
    if ($LASTEXITCODE -ne 0) { throw 'Не удалось определить путь Rust' }
    $llvm = Join-Path $sysroot 'lib\rustlib\x86_64-pc-windows-gnu\bin'
    $tools = Join-Path $PSScriptRoot 'build\tools'
    if (-not (Test-Path -LiteralPath "$llvm\llvm-ar.exe")) {
        throw 'Для локальной сборки выполните rustup component add llvm-tools-preview'
    }
    # llvm-ar dispatches to llvm-dlltool by its executable name. Use LLD for
    # these import libraries as well, including in cargo test executables.
    New-Item -ItemType Directory -Force -Path $tools | Out-Null
    Copy-Item -LiteralPath "$llvm\llvm-ar.exe" -Destination "$tools\dlltool.exe" -Force
    $env:PATH = "$tools;$llvm;$llvm\self-contained;$env:PATH"
    $env:RUSTFLAGS = '-C linker=rust-lld.exe -C linker-flavor=ld.lld -C link-self-contained=yes'
}
