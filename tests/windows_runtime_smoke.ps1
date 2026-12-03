param([string]$Portable = "Releases/windows/YT-Duo-4.7.5-Portable.exe")
$ErrorActionPreference = "Stop"
$exe = (Resolve-Path $Portable).Path
$isolated = Join-Path ([IO.Path]::GetTempPath()) ("ytduo-runtime-test-" + [guid]::NewGuid())
$env:YTDUO_RUNTIME_ROOT = Join-Path $isolated "cache"
$env:YTDUO_HOME = Join-Path $isolated "state"
$env:YTDUO_SELF_TEST_REPORT = Join-Path $isolated "report.json"
# Launcher failures go to an isolated report so a dialog cannot stall tests.
$env:YTDUO_STARTUP_ERROR_REPORT = Join-Path $isolated "error.txt"
New-Item -ItemType Directory -Path $isolated | Out-Null
function Run-Launcher {
    $process = Start-Process $exe -WindowStyle Hidden -Wait -PassThru
    if ($process.ExitCode -ne 0) { throw "Launcher failed: $(Get-Content $env:YTDUO_STARTUP_ERROR_REPORT -ErrorAction SilentlyContinue)" }
}
Run-Launcher
$runtime = Get-ChildItem $env:YTDUO_RUNTIME_ROOT -Directory | Where-Object Name -Match '^[a-f0-9]{64}$'
$old = Join-Path $env:YTDUO_RUNTIME_ROOT ('0' * 64)
New-Item -ItemType Directory $old | Out-Null
Set-Content (Join-Path $old 'in-use.lock') ''
Set-Content (Join-Path $old 'personal.txt') 'keep'
$downloads = Join-Path $runtime.FullName 'YT-Duo Downloads'
New-Item -ItemType Directory $downloads | Out-Null
Set-Content (Join-Path $downloads 'sentinel.txt') 'keep'
Remove-Item -LiteralPath (Join-Path $runtime.FullName "YT-Duo.exe")
$lock = [IO.File]::Open((Join-Path $runtime.FullName 'in-use.lock'), 'Open', 'Read', 'Read')
try {
    $blocked = Start-Process $exe -WindowStyle Hidden -Wait -PassThru
    if ($blocked.ExitCode -ne 1 -or !(Test-Path (Join-Path $downloads 'sentinel.txt'))) {
        throw 'Repair did not respect an active lease'
    }
} finally { $lock.Dispose() }
$first = Start-Process $exe -WindowStyle Hidden -PassThru
$env:YTDUO_SELF_TEST_REPORT = Join-Path $isolated "second.json"
$second = Start-Process $exe -WindowStyle Hidden -PassThru
$first.WaitForExit()
$second.WaitForExit()
if ($first.ExitCode -ne 0 -or $second.ExitCode -ne 0) { throw 'Concurrent repair failed' }
$preserved = @(Get-ChildItem $env:YTDUO_RUNTIME_ROOT -Directory -Filter '*.preserved-*')
if ($preserved.Count -ne 1 -or !(Test-Path (Join-Path $preserved[0].FullName 'YT-Duo Downloads/sentinel.txt')) -or
    !(Test-Path (Join-Path $old 'personal.txt'))) { throw 'Repair did not preserve the original files' }
Remove-Item -LiteralPath (Join-Path $runtime.FullName '_internal/tools/ffprobe.exe')
Run-Launcher
if (!(Test-Path (Join-Path $runtime.FullName '_internal/tools/ffprobe.exe'))) { throw 'Required tool was not restored' }
$report = Get-Content $env:YTDUO_SELF_TEST_REPORT -Raw | ConvertFrom-Json
"Verified version $($report.version), blocked repair with active lease, concurrent repair, missing tool and preserved files in $isolated"
