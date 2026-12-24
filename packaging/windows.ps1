#requires -Version 5.1
$ErrorActionPreference = 'Stop'
$target = 'x86_64-pc-windows-msvc'
$toolchain = "stable-$target"
# Highest rust-version in the locked Windows dependency graph (mongodb).
$minimumRust = [version]'1.94.1'

function Test-ToolFiles($Root, $Names) {
    foreach ($name in $Names) {
        if (!(Test-Path -LiteralPath (Join-Path $Root $name) -PathType Leaf)) { return $false }
    }
    return $true
}

function Test-WindowsSdk($Root) {
    foreach ($dir in Get-ChildItem -LiteralPath "$Root\Lib" -Directory -ErrorAction SilentlyContinue) {
        $v = $dir.Name
        if ($v -match '^10\.0\.\d+\.\d+$' -and (Test-ToolFiles $Root @(
            "Lib\$v\um\x64\kernel32.lib", "Lib\$v\ucrt\x64\ucrt.lib",
            "Include\$v\um\Windows.h", "Include\$v\ucrt\stdio.h", "bin\$v\x64\rc.exe"
        ))) { return $true }
    }
    return $false
}

function Test-Msvc($Root) {
    foreach ($dir in Get-ChildItem -LiteralPath "$Root\VC\Tools\MSVC" -Directory -ErrorAction SilentlyContinue) {
        if (Test-ToolFiles $dir.FullName @('bin\Hostx64\x64\cl.exe','bin\Hostx64\x64\link.exe',
            'bin\Hostx64\x64\lib.exe','lib\x64\libcmt.lib','include\vcruntime.h')) { return $true }
    }
    return $false
}

function Test-Rust($Bin) {
    if (!$Bin -or !(Test-ToolFiles $Bin @('cargo.exe','rustc.exe'))) { return $false }
    $rust = & "$Bin\rustc.exe" -vV
    if ($LASTEXITCODE -ne 0 -or $rust -notcontains "host: $target") { return $false }
    if ($rust[0] -notmatch '^rustc (\d+\.\d+\.\d+)' -or [version]$Matches[1] -lt $minimumRust) { return $false }
    $lib = & "$Bin\rustc.exe" --print target-libdir --target $target
    if ($LASTEXITCODE -ne 0 -or !(Get-ChildItem -LiteralPath $lib -Filter 'libstd-*.rlib' -File -ErrorAction SilentlyContinue)) { return $false }
    & "$Bin\cargo.exe" --version | Out-Null
    return ($LASTEXITCODE -eq 0)
}

function Get-BuildPlan {
    $vsRoot = "${env:ProgramFiles(x86)}\Microsoft Visual Studio"
    $finder = "$vsRoot\Installer\vswhere.exe"
    $instance = $null
    $msvc = $false
    if (Test-Path -LiteralPath $finder) {
        $instances = & $finder -products '*' -version '[17.0,)' -property installationPath
        if ($LASTEXITCODE -ne 0) { throw '无法查询 Visual Studio 安装信息。' }
        foreach ($path in $instances) {
            if (!$instance) { $instance = $path }
            if (Test-Msvc $path) { $instance = $path; $msvc = $true; break }
        }
    }
    $sdk = Get-ItemPropertyValue 'HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots' KitsRoot10 -ErrorAction SilentlyContinue
    if (!$sdk) { $sdk = "${env:ProgramFiles(x86)}\Windows Kits\10" }
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
    $rustHome = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { "$env:USERPROFILE\.rustup" }
    $rustup = "$cargoHome\bin\rustup.exe"
    if (!(Test-Path -LiteralPath $rustup)) {
        $rustup = (Get-Command rustup.exe -CommandType Application -ErrorAction SilentlyContinue).Source
    }
    # Inspect real binaries, avoiding a rustup proxy which could install a toolchain.
    $bin = "$rustHome\toolchains\$toolchain\bin"
    if (!(Test-Rust $bin)) {
        $bin = $null
        if ($rustup) {
            foreach ($installed in Get-ChildItem -LiteralPath "$rustHome\toolchains" -Directory -ErrorAction SilentlyContinue) {
                if ($installed.Name -match '^\d+\.\d+\.\d+-x86_64-pc-windows-msvc$' -and (Test-Rust "$($installed.FullName)\bin")) {
                    $bin = "$($installed.FullName)\bin"
                    break
                }
            }
        } else {
            $cargo = Get-Command cargo.exe -CommandType Application -ErrorAction SilentlyContinue
            if ($cargo) {
                $standalone = Split-Path -Parent $cargo.Source
                if (Test-Rust $standalone) { $bin = $standalone }
            }
        }
    }
    [pscustomobject]@{
        VsPath = if ($instance) { $instance } else { "$vsRoot\2022\BuildTools" }
        Modify = [bool]$instance
        NeedMsvc = !$msvc
        NeedSdk = !(Test-WindowsSdk $sdk)
        SdkPath = $sdk
        CargoHome = $cargoHome
        RustHome = $rustHome
        Rustup = $rustup
        Bin = $bin
    }
}

function Get-InstallItems($Plan) {
    if ($Plan.NeedMsvc -or $Plan.NeedSdk) {
        $action = if ($Plan.Modify) { '补充现有 Visual Studio 组件' } else { '安装 Visual Studio 2022 Build Tools' }
        "$action → $($Plan.VsPath)（系统级，需要管理员权限）"
        if ($Plan.NeedMsvc) { "  MSVC x64/x86 编译器和链接器 → $($Plan.VsPath)\VC\Tools\MSVC" }
        if ($Plan.NeedSdk) { "  Windows SDK 10.0.26100 → $($Plan.SdkPath)" }
    }
    if (!$Plan.Bin) {
        if (!$Plan.Rustup) { "安装 rustup 和 Cargo 启动器 → $($Plan.CargoHome)\bin" }
        "安装或更新 $toolchain（rustc、Cargo、标准库，最低 $minimumRust）→ $($Plan.RustHome)\toolchains\$toolchain"
    }
}

function Install-BuildTools($Plan, $Temp) {
    if ($Plan.Modify) {
        $exe = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\setup.exe"
        $options = @('modify')
    } else {
        $exe = "$Temp\vs_BuildTools.exe"
        Invoke-WebRequest -UseBasicParsing 'https://aka.ms/vs/17/release/vs_BuildTools.exe' -OutFile $exe
        $options = @('--wait')
    }
    $signature = Get-AuthenticodeSignature -LiteralPath $exe
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'CN=Microsoft Corporation,') {
        throw 'Visual Studio 安装器签名校验失败，已停止。'
    }
    $options += @('--passive','--norestart','--installPath',('"'+$Plan.VsPath+'"'))
    if ($Plan.NeedMsvc) { $options += @('--add','Microsoft.VisualStudio.Component.VC.Tools.x86.x64') }
    if ($Plan.NeedSdk) { $options += @('--add','Microsoft.VisualStudio.Component.Windows11SDK.26100') }
    $process = Start-Process -FilePath $exe -ArgumentList $options -WorkingDirectory $Temp -Verb RunAs -Wait -PassThru
    if ($process.ExitCode -in 3010,1641) { throw '请重启 Windows 后重新运行构建脚本。' }
    if ($process.ExitCode -ne 0) { throw "Visual Studio 安装失败，退出码 $($process.ExitCode)。" }
}

function Install-RustTools($Plan, $Temp) {
    if ($Plan.Rustup) {
        & $Plan.Rustup toolchain install $toolchain --profile minimal --no-self-update
    } else {
        $url = "https://static.rust-lang.org/rustup/dist/$target/rustup-init.exe"
        $exe = "$Temp\rustup-init.exe"
        Invoke-WebRequest -UseBasicParsing "$url.sha256" -OutFile "$exe.sha256"
        Invoke-WebRequest -UseBasicParsing $url -OutFile $exe
        $expected = ((Get-Content -LiteralPath "$exe.sha256" -Raw).Trim() -split '\s+')[0]
        if ($expected -ne (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash) { throw 'rustup 安装器校验失败。' }
        & $exe -y --no-modify-path --profile minimal --default-toolchain $toolchain
    }
    if ($LASTEXITCODE -ne 0) { throw "Rust 安装失败，退出码 $LASTEXITCODE。" }
}

function Get-ReadyEnvironment {
    $plan = Get-BuildPlan
    $items = @(Get-InstallItems $plan)
    if (!$items.Count) { return $plan }
    Write-Host '缺少或需要更新以下构建依赖' -ForegroundColor Yellow
    foreach ($item in $items) { Write-Host "  $item" }
    Write-Host "安装器临时目录为 $([IO.Path]::GetTempPath())。安装器可能一并安装必需的共享组件。"
    $answer = Read-Host '确认联网安装以上组件并继续构建？[y/N]'
    if ($answer -notin 'y','yes','是') { throw '已取消，未安装依赖，也未开始构建。' }
    $temp = Join-Path ([IO.Path]::GetTempPath()) ("oce-setup-" + [guid]::NewGuid())
    [void][IO.Directory]::CreateDirectory($temp)
    $protocol = [Net.ServicePointManager]::SecurityProtocol
    try {
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
        if ($plan.NeedMsvc -or $plan.NeedSdk) { Install-BuildTools $plan $temp | Out-Host }
        if (!$plan.Bin) { Install-RustTools $plan $temp | Out-Host }
    } finally {
        [Net.ServicePointManager]::SecurityProtocol = $protocol
        Remove-Item -LiteralPath $temp -Recurse -Force -ErrorAction SilentlyContinue
    }
    $verified = Get-BuildPlan
    $missing = @(Get-InstallItems $verified)
    if ($missing.Count) { throw ("安装后仍缺少以下组件，请检查安装器或重启后再试。"+[Environment]::NewLine+($missing -join [Environment]::NewLine)) }
    return $verified
}

function Invoke-CargoSteps($Cargo) {
    foreach ($step in 'check','test','mirror','release') {
        $options = @(switch ($step) {
            'mirror' { 'build','--features','mirror' }
            'release' { 'build','--release' }
            default { $step }
        })
        & $cargo @options --locked --target $target
        if ($LASTEXITCODE -ne 0) { throw "Cargo $step 失败，退出码 $LASTEXITCODE。" }
    }
}

function Invoke-OceBuild($Plan) {
    Write-Host "环境检查通过，使用 $($Plan.Bin) 中的 Rust。"
    Write-Host "Cargo 依赖缓存位于 $($Plan.CargoHome)，缺失的锁定依赖将自动下载。"
    $env:PATH = "$($Plan.Bin);$env:PATH"
    $env:CARGO_TARGET_DIR = Join-Path $PWD.Path 'target'
    $cargo = Join-Path $Plan.Bin 'cargo.exe'
    Invoke-CargoSteps $cargo
    $exe = "$env:CARGO_TARGET_DIR\$target\release\oce.exe"
    $pe = [IO.BinaryReader]::new([IO.File]::OpenRead($exe))
    try {
        $pe.BaseStream.Position = 60
        $pe.BaseStream.Position = $pe.ReadInt32()
        if ($pe.ReadUInt32() -ne 17744 -or $pe.ReadUInt16() -ne 34404) { throw '构建产物不是 x64 PE 文件。' }
    } finally { $pe.Dispose() }
    $reply = '{"jsonrpc":"2.0","id":7,"method":"ping"}' | & $exe --mcp | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0 -or $reply.id -ne 7 -or $null -eq $reply.result) { throw 'MCP ping 验证失败。' }
    $out = Join-Path $PWD.Path "dist\$target"
    [void][IO.Directory]::CreateDirectory($out)
    $artifact = Join-Path $out 'oce.exe'
    [IO.File]::Copy($exe, $artifact, $true)
    Write-Host "构建成功，产物路径为 $artifact" -ForegroundColor Green
}

if ($MyInvocation.InvocationName -ne '.') {
    try {
        if ($env:OS -ne 'Windows_NT' -or $env:PROCESSOR_ARCHITECTURE -ne 'AMD64') { throw '请在 Windows x64 中运行此脚本。' }
        Set-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
        Write-Host '正在检查 Windows x64 构建环境…'
        $ready = Get-ReadyEnvironment
        Invoke-OceBuild $ready
    } catch {
        Write-Host $_.Exception.Message -ForegroundColor Red
        exit 1
    }
}
