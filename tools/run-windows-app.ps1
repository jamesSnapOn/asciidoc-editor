# Build the web editor and the Tauri host, put them together in
# target\tauri-dev, and start the Windows app. Run it from anywhere in the
# repository. See "Quick start from a checkout" in README.md.
#
#   powershell -ExecutionPolicy Bypass -File tools\run-windows-app.ps1
param(
    # Build the app without starting it.
    [switch]$BuildOnly
)
$ErrorActionPreference = 'Stop'

if ($env:OS -ne 'Windows_NT') {
    throw 'This script builds the Windows app. On a Mac, use tools/run-mac-app.sh.'
}
Set-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)

foreach ($tool in @(
        @('cargo', 'Install Rust from https://rustup.rs/.'),
        @('trunk', 'Run: cargo install trunk --version 0.21.14 --locked'))) {
    if (!(Get-Command $tool[0] -ErrorAction SilentlyContinue)) {
        throw "$($tool[0]) isn't installed. $($tool[1])"
    }
}

# Windows can't replace the program while it runs.
$app = 'target\tauri-dev'
$exe = Join-Path $app 'AsciiDoc Editor.exe'
$running = Get-Process -Name 'AsciiDoc Editor' -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -eq (Join-Path (Get-Location) $exe) }
if ($running) {
    throw 'AsciiDoc Editor is running. Choose File > Quit in the app, then run this script again.'
}

function Invoke-Build([string]$Program, [string[]]$Arguments) {
    & $Program @Arguments
    if ($LASTEXITCODE) { throw "$Program exited with code $LASTEXITCODE." }
}

# Trunk accepts only true or false here, and some shells set NO_COLOR=1.
if ($env:NO_COLOR) { $env:NO_COLOR = 'true' }

Write-Host 'Building the web editor. The first build takes a few minutes.'
Invoke-Build trunk @('build', '--locked', '--dist', 'target/preview')

Write-Host 'Building the Windows app.'
Invoke-Build cargo @('build', '--locked', '--manifest-path', 'src-tauri/Cargo.toml', '--target-dir', 'src-tauri/target')

$web = Join-Path $app 'runtime\web'
if (Test-Path -LiteralPath $web) { Remove-Item -LiteralPath $web -Recurse -Force }
New-Item -ItemType Directory -Force -Path $web | Out-Null
Copy-Item -Path 'target\preview\*' -Destination $web -Recurse
Copy-Item -LiteralPath 'src-tauri\target\debug\asciidoc-editor-review.exe' -Destination $exe -Force

if ($BuildOnly) {
    Write-Host "Built $exe."
} else {
    Write-Host "Starting $exe. Choose File > Quit in the app to stop it."
    Start-Process -FilePath (Join-Path (Get-Location) $exe) -Wait
}
