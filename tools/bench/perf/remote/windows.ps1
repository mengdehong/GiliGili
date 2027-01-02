[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8
$ErrorActionPreference = 'Stop'
$config = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($data)) | ConvertFrom-Json
$user = $config.user
if (-not $user) { $user = (Get-CimInstance Win32_ComputerSystem).UserName }
if (-not $user -or -not $user.Trim()) {
    throw 'Could not detect interactive Windows user; pass --win-user or set GILIGILI_PERF_WIN_USER'
}
$user = $user.Trim()
$userProfile = $null
try {
    $sid = ([System.Security.Principal.NTAccount]$user).Translate([System.Security.Principal.SecurityIdentifier]).Value
    $profileKey = "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\$sid"
    if (Test-Path $profileKey) {
        $userProfile = (Get-ItemProperty -Path $profileKey -Name ProfileImagePath -ErrorAction SilentlyContinue).ProfileImagePath
    }
} catch {}
if (-not $userProfile) {
    $leafUser = ($user -split '\\')[-1]
    $userProfile = Join-Path (Join-Path $env:SystemDrive 'Users') $leafUser
}
$tempRoot = Join-Path $userProfile 'AppData\Local\Temp'
if (-not (Test-Path $tempRoot)) { $tempRoot = $env:TEMP }
$runId = [Guid]::NewGuid().ToString('N')
$taskName = "GiliGiliPerf-$runId"
$runnerScript = Join-Path $tempRoot "giligili-perf-$runId.ps1"
$logFile = Join-Path $tempRoot "giligili-perf-$runId.log"
$exitFile = Join-Path $tempRoot "giligili-perf-$runId.exit"
$runnerContent = @'
param(
    [Parameter(Mandatory=$true)][string]$LogFile,
    [Parameter(Mandatory=$true)][string]$ExitFile
)
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8
$ErrorActionPreference = 'Stop'
$exitCode = 1
try {
    foreach ($scope in @('User', 'Machine')) {
        $vars = [System.Environment]::GetEnvironmentVariables($scope)
        foreach ($entry in $vars.GetEnumerator()) {
            $name = [string]$entry.Key
            if ($name -ieq 'Path' -or $name -ieq 'USERNAME' -or $name -ieq 'USERPROFILE' -or $name -ieq 'TEMP' -or $name -ieq 'TMP') {
                continue
            }
            $existing = [System.Environment]::GetEnvironmentVariable($name, 'Process')
            if ([string]::IsNullOrEmpty($existing)) {
                [System.Environment]::SetEnvironmentVariable($name, [string]$entry.Value, 'Process')
            }
        }
    }
    $pathEntries = @()
    foreach ($scope in @('User', 'Machine')) {
        $scopePath = [System.Environment]::GetEnvironmentVariable('Path', $scope)
        if ($scopePath) {
            $pathEntries += ($scopePath -split ';' | Where-Object { $_ -and $_.Trim() })
        }
    }
    if ($env:PATH) {
        $pathEntries += ($env:PATH -split ';' | Where-Object { $_ -and $_.Trim() })
    }
    if ($env:USERPROFILE) {
        $cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
        if (Test-Path $cargoBin) {
            $pathEntries += $cargoBin
        }
    }
    $seen = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::OrdinalIgnoreCase)
    $mergedPath = @()
    foreach ($entry in $pathEntries) {
        $trimmed = $entry.Trim()
        if ($trimmed -and $seen.Add($trimmed)) {
            $mergedPath += $trimmed
        }
    }
    if ($mergedPath.Count -gt 0) {
        $env:PATH = ($mergedPath -join ';')
    }
    $config = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('@@CONFIG@@')) | ConvertFrom-Json
    foreach ($pair in $config.env) {
        $name, $value = $pair -split '=', 2
        [System.Environment]::SetEnvironmentVariable($name, $value, 'Process')
    }
    Set-Location -LiteralPath $config.repo
    $env:PYTHONIOENCODING = 'utf-8'
    $perfArgs = $config.args
    $prevEap = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        if (Get-Command python -CommandType Application -ErrorAction SilentlyContinue) {
            & python -B -m tools.bench perf @perfArgs 2>&1 | ForEach-Object { "$_" } | Out-File -FilePath $LogFile -Encoding utf8
        } elseif (Get-Command py -CommandType Application -ErrorAction SilentlyContinue) {
            & py -3 -B -m tools.bench perf @perfArgs 2>&1 | ForEach-Object { "$_" } | Out-File -FilePath $LogFile -Encoding utf8
        } else {
            throw 'Python 3.11+ is required'
        }
        if ($null -ne $LASTEXITCODE) {
            $exitCode = [int]$LASTEXITCODE
        } else {
            $exitCode = 0
        }
    } finally {
        $ErrorActionPreference = $prevEap
    }
} catch {
    ($_ | Out-String) | Out-File -FilePath $LogFile -Encoding utf8 -Append
    $exitCode = 1
} finally {
    [System.IO.File]::WriteAllText("$ExitFile.tmp", [string]$exitCode)
    Move-Item -Force "$ExitFile.tmp" $ExitFile
}
'@
$runnerContent = $runnerContent.Replace('@@CONFIG@@', $data)
$registered = $false
$exitCode = 1
try {
    [System.IO.File]::WriteAllText($runnerScript, $runnerContent, [System.Text.UTF8Encoding]::new($false))
    $action = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument "-NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -File `"$runnerScript`" -LogFile `"$logFile`" -ExitFile `"$exitFile`""
    $trigger = New-ScheduledTaskTrigger -Once -At (Get-Date).AddYears(1)
    $principal = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive
    $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit (New-TimeSpan -Seconds $config.timeout)
    Register-ScheduledTask -TaskName $taskName -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Force | Out-Null
    $registered = $true
    Start-ScheduledTask -TaskName $taskName
    $startTime = Get-Date
    $deadline = $startTime.AddSeconds($config.timeout)
    $sawRunning = $false
    while (-not (Test-Path $exitFile)) {
        if ((Get-Date) -ge $deadline) {
            throw "Interactive perf task timed out after $($config.timeout)s"
        }
        $task = Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
        if ($task) {
            if ($task.State -eq 'Running') {
                $sawRunning = $true
            } elseif (($sawRunning -or ((Get-Date) - $startTime).TotalSeconds -ge 15) -and -not (Test-Path $exitFile)) {
                $info = Get-ScheduledTaskInfo -TaskName $taskName -ErrorAction SilentlyContinue
                $codeHex = if ($info) { ('0x{0:X}' -f $info.LastTaskResult) } else { 'unknown' }
                throw "Interactive perf task exited without status marker (state=$($task.State), last_result=$codeHex)"
            }
        }
        Start-Sleep -Seconds 1
    }
    $exitCode = [int]((Get-Content -Raw -Path $exitFile).Trim())
    if (Test-Path $logFile) {
        $logText = Get-Content -Raw -Path $logFile -Encoding UTF8
        if ($logText) {
            [Console]::Out.Write($logText)
        }
    }
} catch {
    if (Test-Path $logFile) {
        $logText = Get-Content -Raw -Path $logFile -Encoding UTF8 -ErrorAction SilentlyContinue
        if ($logText) {
            [Console]::Error.Write($logText)
        }
    }
    [Console]::Error.WriteLine(($_ | Out-String))
    $exitCode = 1
} finally {
    if ($registered) {
        Stop-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
        Unregister-ScheduledTask -TaskName $taskName -Confirm:$false -ErrorAction SilentlyContinue
    }
    Remove-Item -Force -ErrorAction SilentlyContinue $runnerScript, $logFile, $exitFile, "$exitFile.tmp"
}
exit $exitCode
