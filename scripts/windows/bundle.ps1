[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BinaryDir,
    [Parameter(Mandatory)][string]$ResourcesDir,
    [Parameter(Mandatory)][string]$MpvDir,
    [Parameter(Mandatory)][string]$MingwBin,
    [Parameter(Mandatory)][string]$OutputPath
)

$ErrorActionPreference = 'Stop'

$compiler = (Get-Command ISCC.exe -CommandType Application -ErrorAction SilentlyContinue).Source
if (!$compiler -and $IsWindows) {
    $compiler = Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6/ISCC.exe'
    if (!(Test-Path -LiteralPath $compiler -PathType Leaf)) {
        $compiler = $null
    }
}
if (!$compiler) {
    throw 'Install Inno Setup 6.6 or later so ISCC.exe is available.'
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

$output = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputPath)
if ([System.IO.Path]::GetExtension($output) -ine '.exe') {
    throw 'The installer output path must end in .exe.'
}
$outputDir = Split-Path -Parent $output
$outputName = [System.IO.Path]::GetFileNameWithoutExtension($output)
[void][System.IO.Directory]::CreateDirectory($outputDir)

$compilerArguments = @(
    "/O$outputDir"
    "/F$outputName"
    "/DAPP_DIR=$BinaryDir"
    "/DMPV_DIR=$MpvDir"
    "/DVULKAN_DIR=$MingwBin"
    "/DAPP_ICON=$icon"
    "/DAPP_NAME=$($metadata.ProductName)"
    "/DAPP_VERSION=$version"
    "/DWINDOWS_VERSION=$windowsVersion"
    (Join-Path $PSScriptRoot 'installer.iss')
)
& $compiler @compilerArguments
if ($LASTEXITCODE -ne 0) {
    throw "ISCC.exe exited with code $LASTEXITCODE."
}
