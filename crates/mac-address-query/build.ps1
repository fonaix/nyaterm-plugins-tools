param(
    [string]$PluginTool = $env:NYATERM_PLUGIN_TOOL,
    [switch]$Pack
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$defaultTool = Join-Path $root "..\..\..\nyaterm\target\debug\nyaterm-plugin-tool.exe"

if (-not $PluginTool -and (Test-Path $defaultTool)) {
    $PluginTool = (Resolve-Path $defaultTool).Path
}
if (-not $PluginTool -or -not (Test-Path $PluginTool)) {
    throw "找不到 nyaterm-plugin-tool，请通过 -PluginTool 指定或设置 NYATERM_PLUGIN_TOOL。"
}

Push-Location $root
try {
    cargo build --release --target wasm32-unknown-unknown
    if ($LASTEXITCODE -ne 0) { throw "Wasm 构建失败" }

    $core = Join-Path $root "target\wasm32-unknown-unknown\release\mac_address_query.wasm"
    $dist = Join-Path $root "dist"
    if (Test-Path $dist) { Remove-Item -Recurse -Force $dist }
    New-Item -ItemType Directory -Path $dist | Out-Null
    Copy-Item (Join-Path $root "plugin.toml") (Join-Path $dist "plugin.toml")

    & $PluginTool component $core (Join-Path $dist "mac-address-query.wasm")
    if ($LASTEXITCODE -ne 0) { throw "component 转换失败" }

    & $PluginTool inspect $dist
    if ($LASTEXITCODE -ne 0) { throw "inspect 失败" }

    if ($Pack) {
        & $PluginTool pack $dist (Join-Path $root "mac-address-query.zip")
        if ($LASTEXITCODE -ne 0) { throw "pack 失败" }
    }
} finally {
    Pop-Location
}
