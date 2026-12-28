$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$src = [Drawing.Image]::FromFile((Resolve-Path "$PSScriptRoot/../icons/xingtuan.png"))
$sizes = 16,20,24,32,40,48,64,96,128,256
$buffers = foreach($n in $sizes) {
    $thumb = [Drawing.Bitmap]::new($n,$n)
    $g = [Drawing.Graphics]::FromImage($thumb)
    $mem = [IO.MemoryStream]::new()
    try {
        $g.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        $g.PixelOffsetMode = [Drawing.Drawing2D.PixelOffsetMode]::HighQuality
        $g.DrawImage($src, 0, 0, $n, $n)
        $thumb.Save($mem,[Drawing.Imaging.ImageFormat]::Png)
        if($n -eq 128) { [IO.File]::WriteAllBytes("$PSScriptRoot/../ui/xingtuan.png",$mem.ToArray()) }
        if($n -in 16,32) { [IO.File]::WriteAllBytes("$PSScriptRoot/../target/preview-$n.png",$mem.ToArray()) }
        ,$mem.ToArray()
    } finally { $mem.Dispose(); $g.Dispose(); $thumb.Dispose() }
    Start-Sleep -Milliseconds 120
}
$src.Dispose()
$w=[IO.BinaryWriter]::new([IO.File]::Create("$PSScriptRoot/../icons/icon.ico"))
try {
    $w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count)
    $offset = 6+16*$sizes.Count
    foreach($i in 0..($sizes.Count-1)){
        $size = [byte]($sizes[$i]%256)
        $w.Write($size); $w.Write($size); $w.Write([uint16]0)
        $w.Write([uint16]1); $w.Write([uint16]32)
        $w.Write([uint32]$buffers[$i].Length); $w.Write([uint32]$offset)
        $offset += $buffers[$i].Length
    }
    foreach($b in $buffers) { $w.Write([byte[]]$b) }
} finally { $w.Dispose() }
