param(
    [ValidateRange(1, 65535)][int]$Port = 8092,
    [switch]$NoOpen,
    [string]$Assets
)

$ErrorActionPreference = 'Stop'
if (-not $Assets) {
    $Assets = Join-Path $PSScriptRoot 'site'
    if (-not (Test-Path -LiteralPath $Assets)) {
        $Assets = Join-Path $PSScriptRoot 'target/web-dist'
    }
}
$assetRoot = (Resolve-Path -LiteralPath $Assets).Path
if (-not (Test-Path -LiteralPath (Join-Path $assetRoot 'index.html'))) {
    throw 'Simulator assets are missing. Run .\preview.ps1 -Build -Release first.'
}
$assetPrefix = $assetRoot.TrimEnd([IO.Path]::DirectorySeparatorChar) + [IO.Path]::DirectorySeparatorChar
$url = "http://127.0.0.1:$Port/"
$listener = [Net.HttpListener]::new()
$listener.Prefixes.Add($url)
try {
    $listener.Start()
    Write-Host "RP Morse offline simulator: $url"
    Write-Host 'Keep this window open. Press Ctrl+C to stop. No Internet connection is needed.'
    if (-not $NoOpen) { Start-Process $url }
    while ($listener.IsListening) {
        $context = $listener.GetContext()
        try {
            if ($context.Request.HttpMethod -notin @('GET', 'HEAD')) {
                $context.Response.StatusCode = 405
                continue
            }
            $relative = [Uri]::UnescapeDataString($context.Request.Url.AbsolutePath).TrimStart('/')
            if (-not $relative) { $relative = 'index.html' }
            $filePath = [IO.Path]::GetFullPath((Join-Path $assetRoot $relative))
            if (-not $filePath.StartsWith($assetPrefix, [StringComparison]::OrdinalIgnoreCase) -or
                -not [IO.File]::Exists($filePath)) {
                $context.Response.StatusCode = 404
                continue
            }
            $context.Response.ContentType = switch ([IO.Path]::GetExtension($filePath)) {
                '.html' { 'text/html; charset=utf-8' }
                '.js'   { 'text/javascript; charset=utf-8' }
                '.wasm' { 'application/wasm' }
                '.css'  { 'text/css; charset=utf-8' }
                default { 'application/octet-stream' }
            }
            $bytes = [IO.File]::ReadAllBytes($filePath)
            $context.Response.ContentLength64 = $bytes.Length
            $context.Response.Headers['Cache-Control'] = 'no-cache'
            if ($context.Request.HttpMethod -eq 'GET') {
                $context.Response.OutputStream.Write($bytes, 0, $bytes.Length)
            }
        } catch {
            $context.Response.StatusCode = 500
        } finally {
            $context.Response.Close()
        }
    }
} finally {
    $listener.Close()
}
