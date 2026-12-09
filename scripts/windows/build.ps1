[CmdletBinding()]
param(
    [string]$OutputPath,
    [switch]$Check,
    [string]$MpvDir = 'C:/deps/mpv',
    [string]$MingwBin = 'C:/msys64/mingw64/bin'
)

$ErrorActionPreference = 'Stop'
if (!$Check -and !$OutputPath) { throw 'Specify -OutputPath to build an installer.' }
$target = 'x86_64-pc-windows-gnu'
$rustBin = Join-Path $HOME '.cargo/bin'
$env:Path = "$rustBin;$MingwBin;$env:Path"
$env:CARGO_TARGET_DIR = Join-Path $env:LOCALAPPDATA 'GiliGiliBuild/target'
$env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS = "-Lnative=$MpvDir"
$env:CARGO_PROFILE_DIST_LTO = 'thin'
$env:CARGO_BUILD_JOBS = '2'

foreach ($tool in @('rustup.exe', 'gcc.exe', 'windres.exe')) {
    if (!(Get-Command $tool -CommandType Application -ErrorAction SilentlyContinue)) {
        throw "Required build tool is missing: $tool"
    }
}
if (!$env:GPUI_FXC_PATH -or !(Test-Path -LiteralPath $env:GPUI_FXC_PATH -PathType Leaf)) {
    $fxc = Get-Command fxc.exe -CommandType Application -ErrorAction SilentlyContinue
    if ($fxc) {
        $env:GPUI_FXC_PATH = $fxc.Source
    } else {
        $sdkTools = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits/10/bin/*/x64/fxc.exe'
        $env:GPUI_FXC_PATH = Get-ChildItem -Path $sdkTools -File -ErrorAction SilentlyContinue |
            Where-Object { $_.Directory.Parent.Name -as [version] } |
            Sort-Object { [version]$_.Directory.Parent.Name } -Descending |
            Select-Object -First 1 -ExpandProperty FullName
    }
}
if (!$env:GPUI_FXC_PATH) { throw 'Install the Windows SDK so fxc.exe is available.' }

foreach ($file in @((Join-Path $MpvDir 'libmpv-2.dll'), (Join-Path $MingwBin 'vulkan-1.dll'))) {
    if (!(Test-Path -LiteralPath $file -PathType Leaf)) {
        throw "Required Windows library is missing: $file"
    }
}

$mutex = [System.Threading.Mutex]::new($false, 'Global\GiliGiliWindowsBuild')
$locked = $false
try {
    try {
        $locked = $mutex.WaitOne()
    } catch [System.Threading.AbandonedMutexException] {
        $locked = $true
    }

    New-Item -ItemType Directory -Force -Path $env:CARGO_TARGET_DIR | Out-Null
    [IO.File]::WriteAllText((Join-Path $env:CARGO_TARGET_DIR '.ci-last-used'), '')
    Set-Location -LiteralPath (Join-Path $PSScriptRoot '../..')
    $toolchain = & rustup show active-toolchain
    if ($LASTEXITCODE -ne 0 -or !$toolchain) { throw 'Rust toolchain installation failed.' }
    $version = ($toolchain -split '\s+')[0] -replace '-(x86_64|aarch64)-pc-windows-(gnu|msvc)$', ''
    $toolchain = "$version-$target"

    & rustup toolchain install $toolchain --profile minimal --no-self-update
    if ($LASTEXITCODE -ne 0) { throw 'Windows GNU Rust toolchain installation failed.' }

    if ($Check) {
        & rustup run $toolchain cargo check --locked --profile dist --package giligili --bin giligili --target $target
        if ($LASTEXITCODE -ne 0) { throw 'Cargo check failed.' }
        return
    }

    $artifact = $null
    $resources = @{}
    & rustup run $toolchain cargo build --locked --profile dist --package giligili --bin giligili --target $target --message-format=json-render-diagnostics |
        ForEach-Object {
            $message = ConvertFrom-Json -InputObject $_
            if ($message.reason -eq 'build-script-executed') {
                $resources[$message.package_id] = $message.out_dir
            } elseif ($message.reason -eq 'compiler-artifact' -and $message.target.name -eq 'giligili' -and $message.executable) {
                $artifact = $message
            } elseif ($message.reason -eq 'compiler-message' -and $message.message.rendered) {
                [Console]::Error.Write($message.message.rendered)
            }
        }
    if ($LASTEXITCODE -ne 0) { throw 'Cargo build failed.' }
    if (!$artifact -or !$resources.ContainsKey($artifact.package_id)) {
        throw 'Cargo did not report the executable and its resource directory.'
    }

    & (Join-Path $PSScriptRoot 'bundle.ps1') -BinaryDir (Split-Path -Parent $artifact.executable) `
        -ResourcesDir $resources[$artifact.package_id] -MpvDir $MpvDir -MingwBin $MingwBin -OutputPath $OutputPath
} finally {
    if ($locked) { $mutex.ReleaseMutex() }
    $mutex.Dispose()
}
