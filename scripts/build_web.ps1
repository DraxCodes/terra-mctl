#Requires -Version 5.1
Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$RepoRoot = Split-Path -Parent $PSScriptRoot
$OutDir = Join-Path $RepoRoot "web\pkg"
$WasmArtifact = Join-Path $RepoRoot "target\wasm32-unknown-unknown\release\terra_mctl.wasm"

Push-Location $RepoRoot
try {
    if (-not (Get-Command "wasm-bindgen" -ErrorAction SilentlyContinue)) {
        Write-Host ""
        Write-Host "[terra-mctl] 'wasm-bindgen' CLI was not found on PATH." -ForegroundColor Yellow
        Write-Host "Install it with:" -ForegroundColor Cyan
        Write-Host "  cargo install wasm-bindgen-cli" -ForegroundColor White
        Write-Host "And ensure the WASM Rust target is installed:" -ForegroundColor Cyan
        Write-Host "  rustup target add wasm32-unknown-unknown" -ForegroundColor White
        Write-Host ""
        exit 1
    }

    Write-Host "[terra-mctl] Building release WASM library..." -ForegroundColor Green
    cargo build --release --target wasm32-unknown-unknown --lib
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build failed with exit code $LASTEXITCODE"
    }

    if (-not (Test-Path $WasmArtifact)) {
        throw "Expected WASM artifact not found at: $WasmArtifact"
    }

    if (-not (Test-Path $OutDir)) {
        New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
    }

    Write-Host "[terra-mctl] Running wasm-bindgen -> $OutDir" -ForegroundColor Green
    wasm-bindgen --target web --out-dir $OutDir --no-typescript $WasmArtifact
    if ($LASTEXITCODE -ne 0) {
        throw "wasm-bindgen failed with exit code $LASTEXITCODE"
    }

    Write-Host "[terra-mctl] Web/Wallpaper Engine bundle ready in web/pkg/" -ForegroundColor Green
}
finally {
    Pop-Location
}
