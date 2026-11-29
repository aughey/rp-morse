param(
    [switch]$Build,
    [switch]$Release,
    [switch]$NoOpen,
    [ValidateRange(1, 65535)][int]$Port = 8090
)

$ErrorActionPreference = 'Stop'
if (-not (Get-Command trunk -ErrorAction SilentlyContinue)) {
    throw 'Install Trunk first: cargo +stable install trunk --locked'
}
$previousToolchain = $env:RUSTUP_TOOLCHAIN
Push-Location $PSScriptRoot
try {
    $env:RUSTUP_TOOLCHAIN = 'stable'
    $trunkArgs = @('--config', 'web/Trunk.toml')
    if ($Release) { $trunkArgs += '--release' }
    if ($Build) {
        & trunk build @trunkArgs
    } else {
        $trunkArgs += @('--port', "$Port")
        if (-not $NoOpen) { $trunkArgs += '--open' }
        & trunk serve @trunkArgs
    }
    if ($LASTEXITCODE -ne 0) { throw "Trunk exited with code $LASTEXITCODE" }
} finally {
    $env:RUSTUP_TOOLCHAIN = $previousToolchain
    Pop-Location
}
