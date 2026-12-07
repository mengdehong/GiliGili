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

$makeAppx = (Get-Command MakeAppx.exe -CommandType Application -ErrorAction SilentlyContinue).Source
if (!$makeAppx) {
    $sdkBin = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits/10/bin'
    $makeAppx = Get-ChildItem -LiteralPath $sdkBin -Directory -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -as [version] } |
        Sort-Object { [version]$_.Name } -Descending |
        ForEach-Object { Join-Path $_.FullName 'x64/MakeAppx.exe' } |
        Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } |
        Select-Object -First 1
}
if (!$makeAppx) {
    throw 'Install the Windows SDK so MakeAppx.exe is available.'
}

[xml]$manifest = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'AppxManifest.xml') -Raw
$manifest.Package.Identity.SetAttribute('Version', $Version)
$manifest.Save((Join-Path $PayloadDir 'AppxManifest.xml'))

foreach ($size in 44, 50, 150) {
    Copy-Item -LiteralPath (Join-Path $ResourcesDir "msix-logo-$size.png") -Destination $PayloadDir
}

[void][System.IO.Directory]::CreateDirectory((Split-Path -Parent $output))
& $makeAppx pack /o /d $PayloadDir /p $output
if ($LASTEXITCODE -ne 0) {
    throw "MakeAppx.exe exited with code $LASTEXITCODE."
}
