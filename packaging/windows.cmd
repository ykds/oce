@echo off
setlocal
pushd "%~dp0.." || exit /b 1
set "TARGET=x86_64-pc-windows-msvc"
set "CARGO_TARGET_DIR=%CD%\target"
where cargo.exe >nul 2>&1 || goto missing
cargo check --locked --target %TARGET% || goto failed
cargo test --locked --target %TARGET% || goto failed
cargo build --locked --features mirror --target %TARGET% || goto failed
cargo build --locked --release --target %TARGET% || goto failed
set "OCE_EXE=%CARGO_TARGET_DIR%\%TARGET%\release\oce.exe"
powershell.exe -NoProfile -NonInteractive -Command "$ErrorActionPreference='Stop'; $pe=[IO.BinaryReader]::new([IO.File]::OpenRead($env:OCE_EXE)); try { $pe.BaseStream.Position=60; $pe.BaseStream.Position=$pe.ReadInt32(); if ($pe.ReadUInt32() -ne 17744 -or $pe.ReadUInt16() -ne 34404) {throw 'Expected an x64 PE executable'} } finally {$pe.Dispose()}; $reply=@{jsonrpc='2.0';id=7;method='ping'} | ConvertTo-Json -Compress | & $env:OCE_EXE --mcp | ConvertFrom-Json; if ($LASTEXITCODE -ne 0 -or $reply.id -ne 7 -or $null -eq $reply.result) {throw 'MCP smoke test failed'}" || goto failed
if not exist "dist\%TARGET%" mkdir "dist\%TARGET%" || goto failed
copy /Y "%OCE_EXE%" "dist\%TARGET%\oce.exe" >nul || goto failed
echo Verified Windows x64 build: "%CD%\dist\%TARGET%\oce.exe"
popd
exit /b 0
:missing
echo Install Rust stable x64 MSVC, Visual Studio C++ Build Tools and Windows SDK first.
:failed
echo Build or verification failed. See the first error above.
popd
pause
exit /b 1
