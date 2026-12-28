$ErrorActionPreference='Stop'
Set-Location -LiteralPath (Resolve-Path "$PSScriptRoot/..")
$version=(Select-String -Path Cargo.toml -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
$env:CARGO_BUILD_JOBS='2'
$maker=Get-Command makensis.exe -ErrorAction SilentlyContinue
if($maker){$exe=$maker.Source}else{$exe="$env:LOCALAPPDATA\tauri\NSIS\Bin\makensis.exe"}
if(!(Test-Path -LiteralPath $exe)) {throw '缺少 NSIS 3'}
cargo build --release --locked
if($LASTEXITCODE){throw 'Rust 构建失败'}
New-Item "dist/$version" -ItemType Directory -Force | Out-Null
Copy-Item -LiteralPath target/release/Xingtuan.exe -Destination "dist/$version/星团.exe" -Force
& $exe "/DVERSION=$version" /INPUTCHARSET UTF8 tools/setup.nsi
if($LASTEXITCODE){throw '安装程序构建失败'}
Get-FileHash -Path "dist/$version/*.exe" | Format-Table -AutoSize
