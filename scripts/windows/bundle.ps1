[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BinaryDir,
    [Parameter(Mandatory)][string]$ResourcesDir,
    [Parameter(Mandatory)][string]$MpvDir,
    [Parameter(Mandatory)][string]$MingwBin,
    [Parameter(Mandatory)][string]$OutputPath
)

$ErrorActionPreference = 'Stop'

$compiler = (Get-Command makensis -CommandType Application -ErrorAction SilentlyContinue).Source
if (!$compiler -and $IsWindows) {
    $compiler = Join-Path ${env:ProgramFiles(x86)} 'NSIS/makensis.exe'
    if (!(Test-Path -LiteralPath $compiler -PathType Leaf)) {
        $compiler = $null
    }
}
if (!$compiler) {
    throw 'Install NSIS so makensis is available.'
}

$BinaryDir = (Resolve-Path -LiteralPath $BinaryDir).ProviderPath
$version = (Get-Content -LiteralPath (Join-Path $ResourcesDir 'release-version') -Raw).Trim()
$icon = (Resolve-Path -LiteralPath (Join-Path $ResourcesDir 'giligili.ico')).ProviderPath
$metadata = (Get-Item -LiteralPath (Join-Path $BinaryDir 'giligili.exe')).VersionInfo
if (!$metadata.ProductName -or $metadata.ProductVersion -cne $version) {
    throw "Executable metadata does not match the Cargo build version $version."
}
$windowsVersion = @($metadata.ProductMajorPart, $metadata.ProductMinorPart, $metadata.ProductBuildPart, $metadata.ProductPrivatePart) -join '.'
$MpvDir = (Resolve-Path -LiteralPath $MpvDir).ProviderPath
$MingwBin = (Resolve-Path -LiteralPath $MingwBin).ProviderPath
$webViewLoaders = @(
    Get-ChildItem -LiteralPath (Join-Path $BinaryDir 'build/webview2-com-sys') -Directory | ForEach-Object {
        Get-Item -LiteralPath (Join-Path $_.FullName 'out/x64/WebView2Loader.dll') -ErrorAction SilentlyContinue
    }
)
if ($webViewLoaders.Count -ne 1) {
    throw "Expected one x64 WebView2Loader.dll in $BinaryDir, found $($webViewLoaders.Count)."
}

$output = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputPath)
[void][System.IO.Directory]::CreateDirectory((Split-Path -Parent $output))
$define = if ($IsWindows) { '/D' } else { '-D' }

$compilerArguments = @(
    "${define}APP_DIR=$BinaryDir"
    "${define}MPV_DIR=$MpvDir"
    "${define}VULKAN_DIR=$MingwBin"
    "${define}WEBVIEW_DIR=$($webViewLoaders[0].DirectoryName)"
    "${define}OUTPUT_PATH=$output"
    "${define}APP_ICON=$icon"
    "${define}APP_NAME=$($metadata.ProductName)"
    "${define}APP_VERSION=$version"
    "${define}WINDOWS_VERSION=$windowsVersion"
    (Join-Path $PSScriptRoot 'installer.nsi')
)
& $compiler @compilerArguments
if ($LASTEXITCODE -ne 0) {
    throw "makensis exited with code $LASTEXITCODE."
}
