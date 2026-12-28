$ErrorActionPreference='Stop'
Set-Location -LiteralPath (Resolve-Path "$PSScriptRoot/..")
$version=(Select-String -Path Cargo.toml -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
$ico=[IO.File]::ReadAllBytes((Resolve-Path 'icons/icon.ico'))
$entries=[BitConverter]::ToUInt16($ico,4)
if($entries -ne 10){throw 'ICO 格式不正确'}
Add-Type -TypeDefinition @"
using System;
using System.IO;
public static class IconVerify {
  public static int Count(byte[] exe,byte[] ico) {
    int count=0;
    for(int j=0;j<BitConverter.ToUInt16(ico,4);j++) {
      int n=BitConverter.ToInt32(ico,6+16*j+8);
      int p=BitConverter.ToInt32(ico,6+16*j+12);
      for(int i=0;i<=exe.Length-n;i++) {
        if(exe[i]!=ico[p])continue;
        int k=1;while(k<n && exe[i+k]==ico[p+k])k++;
        if(k==n){count++;break;}
      }
    }
    return count;
  }
}
"@
foreach ($binary in Get-ChildItem "dist/$version/*.exe") {
  $bytes=[IO.File]::ReadAllBytes($binary.FullName)
  $offset=[BitConverter]::ToInt32($bytes,60)
  $gui=[BitConverter]::ToUInt16($bytes,$offset+92)
  $matchesIcon=[IconVerify]::Count($bytes,$ico)
  if($gui -ne 2 -or $matchesIcon -ne $entries -or $binary.VersionInfo.ProductName -ne '星团'){throw "程序资源核对失败 $($binary.Name) GUI=$gui ICO=$matchesIcon"}
  "$($binary.Name) | $($binary.Length) bytes | Windows GUI | ICO $matchesIcon / $entries"
}
$p=Start-Process -WindowStyle Hidden -FilePath (Resolve-Path "dist/$version/星团.exe") -ArgumentList '--smoke-test' -PassThru -Wait
if($p.ExitCode -ne 0){ throw "程序启动自检失败 $($p.ExitCode)" }
'启动自检通过'
