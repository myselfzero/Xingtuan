param([Parameter(Mandatory=$true)][string]$Source)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
foreach ($agent in 'codex','claude','antigravity','deepseek','grok') {
    $src = [System.Drawing.Image]::FromFile((Join-Path $Source "$agent.png"))
    $thumb = [System.Drawing.Bitmap]::new(160,160)
    $g = [System.Drawing.Graphics]::FromImage($thumb)
    try {
        $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
        $g.DrawImage($src, 0, 0, 160, 160)
        $thumb.Save((Join-Path $PSScriptRoot "../ui/avatars/$agent.png"),[System.Drawing.Imaging.ImageFormat]::Png)
    } finally { $g.Dispose(); $thumb.Dispose(); $src.Dispose() }
    Start-Sleep -Milliseconds 125
}
