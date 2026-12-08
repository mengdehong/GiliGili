[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$PayloadDir,
    [Parameter(Mandatory)][string]$ResourcesDir,
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][string]$OutputPath
)

$ErrorActionPreference = 'Stop'

$output = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputPath)
if ([System.IO.Path]::GetExtension($output) -ine '.msix') {
    throw 'The package output path must end in .msix.'
}

function Find-SdkTool([string]$Name) {
    $command = Get-Command $Name -CommandType Application -ErrorAction SilentlyContinue
    if ($command) {
        return $command.Source
    }

    $sdkBin = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits/10/bin'
    $tool = Get-ChildItem -LiteralPath $sdkBin -Directory -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -as [version] } |
        Sort-Object { [version]$_.Name } -Descending |
        ForEach-Object { Join-Path $_.FullName "x64/$Name" } |
        Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } |
        Select-Object -First 1
    if (!$tool) {
        throw "Install the Windows SDK so $Name is available."
    }
    return $tool
}

$makeAppx = Find-SdkTool 'MakeAppx.exe'
$makePri = Find-SdkTool 'MakePri.exe'
$PayloadDir = (Resolve-Path -LiteralPath $PayloadDir).ProviderPath

[xml]$manifest = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'AppxManifest.xml') -Raw
$manifest.Package.Identity.SetAttribute('Version', $Version)
$manifest.Save((Join-Path $PayloadDir 'AppxManifest.xml'))

Copy-Item -LiteralPath (Join-Path $ResourcesDir 'msix-assets') -Destination $PayloadDir -Recurse -Force

$priConfig = Join-Path $PSScriptRoot 'priconfig.xml'
$resourceIndex = Join-Path $PayloadDir 'resources.pri'
& $makePri new /pr $PayloadDir /cf $priConfig /of $resourceIndex /o
if ($LASTEXITCODE -ne 0) {
    throw "MakePri.exe exited with code $LASTEXITCODE."
}

[void][System.IO.Directory]::CreateDirectory((Split-Path -Parent $output))
& $makeAppx pack /o /d $PayloadDir /p $output
if ($LASTEXITCODE -ne 0) {
    throw "MakeAppx.exe exited with code $LASTEXITCODE."
}
