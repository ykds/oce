# Run after packaging/windows.cmd from an interactive Windows desktop.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root 'target\x86_64-pc-windows-msvc\debug\oce.exe'
$work = Join-Path ([IO.Path]::GetTempPath()) ("OCE mirror " + [guid]::NewGuid())
$tools = Join-Path $work '.tools'
[void][IO.Directory]::CreateDirectory($tools)
Write-Host "Snapshots: $work"
$app = Start-Process -FilePath $exe -WorkingDirectory $work -PassThru
function Invoke-OceMirrorAction([string]$action) {
    $pending = Join-Path $tools 'pending'
    $frame = Join-Path $tools 'frame.png'
    [IO.File]::WriteAllText($pending, $action)
    [IO.File]::Move($pending, (Join-Path $tools 'action'))
    if ($action -eq 'quit') {
        if (!$app.WaitForExit(15000) -or $app.ExitCode -ne 0) { throw 'Abnormal mirror exit' }
        return
    }
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while (!(Test-Path -LiteralPath $frame)) {
        if ($app.HasExited) { throw "Mirror exited during $action ($($app.ExitCode))" }
        if ($timer.Elapsed.TotalSeconds -gt 30) { throw "Frame timeout during $action" }
        Start-Sleep -Milliseconds 100
    }
    $script:sequence++
    $snapshot = Join-Path $work "$script:sequence-$action.png"
    [IO.File]::Move($frame, $snapshot)
    if ((Get-Item -LiteralPath $snapshot).Length -lt 1000) { throw "Invalid frame for $action" }
    Write-Host "Captured $action"
}
$script:sequence = 0
try {
    foreach ($action in 'capture','history','escape','menu-quick','menu-main','hotkey','menu-main','close-window','escape','quit') {
        Invoke-OceMirrorAction $action
    }
    Write-Host 'Mirror actions completed. Inspect the snapshots and check the native windows manually.'
} finally {
    if (!$app.HasExited) { $app.Kill() }
    $app.Dispose()
}
