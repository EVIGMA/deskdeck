$ErrorActionPreference = "Stop"
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

Push-Location $PSScriptRoot
try {
    Write-Host "Building DeskDeck (release)..." -ForegroundColor Cyan
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }

    $outDir = Join-Path $PSScriptRoot "dist"
    New-Item -ItemType Directory -Force -Path $outDir | Out-Null

    Copy-Item (Join-Path $PSScriptRoot "target\release\deskdeck.exe") (Join-Path $outDir "deskdeck.exe") -Force

    # Copy WebView2Loader.dll alongside the binary for windows-gnu target
    $loader = Get-ChildItem "$env:USERPROFILE\.cargo\registry\src" -Recurse -Filter "WebView2Loader.dll" -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -match "x64" } |
        Select-Object -First 1
    if ($loader) {
        Copy-Item $loader.FullName (Join-Path $outDir "WebView2Loader.dll") -Force
        Copy-Item $loader.FullName (Join-Path $PSScriptRoot "target\release\WebView2Loader.dll") -Force
        Write-Host "Bundled WebView2Loader.dll from $($loader.FullName)" -ForegroundColor DarkGray
    }

    $sizeMb = [Math]::Round((Get-Item (Join-Path $outDir "deskdeck.exe")).Length / 1MB, 2)
    Write-Host "Done! Binary ready at $outDir\deskdeck.exe ($sizeMb MB)" -ForegroundColor Green
} finally {
    Pop-Location
}
