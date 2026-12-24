# Run in a child scope. No network calls, UAC prompts or real installers.
& {
    . (Join-Path $PSScriptRoot '../packaging/windows.ps1')
    function Assert-Condition($Ok, $Message) {
        if (!$Ok) { throw $Message }
    }
    function New-TestPlan($Msvc, $Sdk, $Rust) {
        [pscustomobject]@{
            NeedMsvc = $Msvc
            NeedSdk = $Sdk
            VsPath = 'C:\开发 工具\VS'
            Modify = $true
            SdkPath = 'C:\Windows Kits\10'
            Bin = if (!$Rust) { 'C:\Rust\bin' }
            RustHome = 'C:\Rust'
            CargoHome = 'C:\Cargo'
            Rustup = $null
        }
    }
    function Get-BuildPlan { $state.Checks++; return $state.Plan }
    function Read-Host($Prompt) { $state.Prompts++; return $state.Answer }
    function Install-BuildTools($Plan,$Temp) {
        $state.VS++
        if ($state.Fail) { throw 'installer failed' }
        $Plan.NeedMsvc = $Plan.NeedSdk = $false
    }
    function Install-RustTools($Plan,$Temp) {
        $state.Rust++
        if (!$state.Incomplete) { $Plan.Bin = 'C:\Rust\bin' }
        'installer output'
    }
    function Invoke-Scenario($Plan, $Answer, $ExpectedError = '') {
        $state = @{Plan=$Plan; Answer=$Answer; Checks=0; Prompts=0; VS=0; Rust=0
            Fail=($ExpectedError -eq 'installer failed'); Incomplete=($ExpectedError -eq '安装后仍缺少')}
        $failure = ''
        try { $ready = Get-ReadyEnvironment } catch { $failure = $_.Exception.Message }
        if ($ExpectedError) {
            Assert-Condition ($failure.StartsWith($ExpectedError)) "Expected $ExpectedError, got $failure"
        } else {
            Assert-Condition (!$failure -and $ready.Bin -and @($ready).Count -eq 1) "Bad build plan $failure"
        }
        return "$($state.Checks)/$($state.Prompts)/$($state.VS)/$($state.Rust)"
    }
    $all = New-TestPlan 1 1 1
    $summary = (Get-InstallItems $all) -join ' '
    foreach ($part in @($all.VsPath,$all.SdkPath,$all.RustHome,$all.CargoHome,'MSVC','Windows SDK','rustup')) {
        Assert-Condition ($summary.Contains($part)) "Missing $part"
    }
    Assert-Condition ((Invoke-Scenario (New-TestPlan 0 0 0) '') -eq '1/0/0/0') 'Ready environment prompted'
    foreach ($answer in @('','N','other')) {
        Assert-Condition ((Invoke-Scenario $all $answer '已取消') -eq '1/1/0/0') 'Cancellation failed'
    }
    Assert-Condition ((Invoke-Scenario (New-TestPlan 0 1 0) 'Y') -eq '2/1/1/0') 'SDK only'
    Assert-Condition ((Invoke-Scenario (New-TestPlan 0 0 1) '是') -eq '2/1/0/1') 'Rust only'
    Assert-Condition ((Invoke-Scenario (New-TestPlan 1 1 1) 'yes') -eq '2/1/1/1') 'Full installation'
    Assert-Condition ((Invoke-Scenario (New-TestPlan 1 1 1) 'y' 'installer failed') -eq '1/1/1/0') 'Installer failure'
    Assert-Condition ((Invoke-Scenario (New-TestPlan 0 0 1) 'y' '安装后仍缺少') -eq '2/1/0/1') 'Incomplete installation'
    function Invoke-TestCargo {
        $calls.Add(($args -join ' '))
        if ($args[0] -eq $failOn) { $global:LASTEXITCODE = 1 } else { $global:LASTEXITCODE = 0 }
    }
    $previousExit = $global:LASTEXITCODE
    try {
        $calls = [Collections.Generic.List[string]]::new()
        $failOn = ''
        Invoke-CargoSteps 'Invoke-TestCargo'
        $expected = 'check','test','build --features mirror','build --release' | ForEach-Object { "$_ --locked --target $target" }
        Assert-Condition (($calls -join '|') -eq ($expected -join '|')) 'Cargo arguments or order changed'
        $calls.Clear()
        $failOn = 'test'
        $stopped = $false
        try { Invoke-CargoSteps 'Invoke-TestCargo' } catch { $stopped = $_.Exception.Message.StartsWith('Cargo test') }
        Assert-Condition ($stopped -and $calls.Count -eq 2) 'Cargo failure did not stop the build'
    } finally { $global:LASTEXITCODE = $previousExit }
    Write-Host 'Windows build preflight tests passed.'
}
