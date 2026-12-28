# Builds dist\devlighten-<version>-windows-x64-setup.exe. Needs Rust and Inno Setup.
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

# Without this, the programs would need the Visual C++ runtime.
$env:RUSTFLAGS = "-C target-feature=+crt-static"
cargo build --release --locked --workspace
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.*)"').Matches[0].Groups[1].Value
$iscc = Get-Item "${env:ProgramFiles(x86)}\Inno Setup *\ISCC.exe", "$env:ProgramFiles\Inno Setup *\ISCC.exe" -ErrorAction SilentlyContinue |
    Select-Object -Last 1
if (-not $iscc) { throw "Inno Setup not found: choco install innosetup" }
& $iscc.FullName /Qp "/DVersion=$version" packaging\windows.iss
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Get-Item dist\*-setup.exe
