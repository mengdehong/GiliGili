$mutex = [System.Threading.Mutex]::new($false, 'Global\GiliGiliWindowsBuild')
$locked = $false
try {
    try {
        $locked = $mutex.WaitOne(0)
    } catch [System.Threading.AbandonedMutexException] {
        $locked = $true
    }
    if (!$locked) {
        Write-Output 'Skipped: Windows build is active.'
        return
    }

    function Invoke-Prune($Directory, $Timestamp, [int]$Days) {
        if (!$Directory -or ($Directory.Attributes -band [IO.FileAttributes]::ReparsePoint)) { return }
        if ($Days -ne 0 -and $Timestamp.LastWriteTimeUtc -gt [DateTime]::UtcNow.AddDays(-$Days)) { return }
        Write-Output "[$Action] $($Directory.FullName)"
        if ($Action -eq 'apply') { Remove-Item -LiteralPath $Directory.FullName -Recurse -Force }
    }

    $target = Get-Item -LiteralPath (Join-Path $env:LOCALAPPDATA 'GiliGiliBuild/target') -Force -ErrorAction SilentlyContinue
    if ($target -and $target.PSIsContainer) {
        $marker = Get-Item -LiteralPath (Join-Path $target.FullName '.ci-last-used') -Force -ErrorAction SilentlyContinue
        if (!$marker -or ($marker.Attributes -band [IO.FileAttributes]::ReparsePoint)) { $marker = $target }
        Invoke-Prune $target $marker $CacheDays
    }
    Get-ChildItem -LiteralPath $HOME -Directory -Filter 'giligili-ci-*' | ForEach-Object {
        if ($_.Name -match '^giligili-ci-[0-9a-f]{32}$') { Invoke-Prune $_ $_ $JobDays }
    }
} finally {
    if ($locked) { $mutex.ReleaseMutex() }
    $mutex.Dispose()
}
