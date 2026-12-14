#requires -Version 7.0
# SPDX-License-Identifier: GPL-3.0-only
<#
.SYNOPSIS
Measure previously generated 1:4 maps on Windows. Does not run the solver.
.EXAMPLE
pwsh -File ./measure.ps1 -Metrics ../metrics/target/release/mapweave-metrics.exe
.EXAMPLE
pwsh -File ./measure.ps1 -Metrics ./metrics.exe -Root ./runs -Out ./scores
.DESCRIPTION
Reads Root/<level>/<image>/{original.png,map.png,mixed.png,report.json}.
Defaults to the script directory, writing metrics.csv and colors.csv there.
The metrics tool checks mixed.png against the actual 2x2 map samples.
For each 64x64 flat chart tile, average uses the unrounded linear RGB
mean of all 128x128 map pixels. dL and dC are actual minus target, dh is
wrapped to [-180,180) degrees and blank if either chroma is below 0.003.
de_x100 scores the tile mean, mean_de_x100 averages the 4096 group errors.
mode_rgb counts unordered 2x2 RGB tuples, breaking ties by ordinal RGB order.
#>
param(
    [Alias('Tool')][string]$Metrics = (Join-Path $PSScriptRoot '../metrics/target/release/mapweave-metrics.exe'),
    [string]$Root = $PSScriptRoot,
    [string]$Out = $Root,
    [string[]]$Levels = @('100','50','25','10','0','adaptive'),
    [string[]]$Images = @('chart','warm','gradient','fuji')
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 3
Add-Type -AssemblyName System.Drawing
$Metrics = (Resolve-Path -LiteralPath $Metrics).Path
$Root = (Resolve-Path -LiteralPath $Root).Path

$linear = [double[]]@(foreach ($v in 0..255) {
    $s = $v / 255.0
    if ($s -le 0.04045) { $s / 12.92 } else { [Math]::Pow(($s + 0.055) / 1.055, 2.4) }
})
function Get-MeanHex([double[]]$rgb) {
    $hex = '#'
    foreach ($v in $rgb) {
        $s = if ($v -le 0.0031308) { 12.92*$v } else { 1.055*[Math]::Pow($v,1/2.4)-0.055 }
        $hex += ([int][Math]::Floor($s*255+0.5)).ToString('X2')
    }
    $hex
}
function ConvertTo-OKLab([double[]]$rgb) {
    $r,$g,$b = $rgb
    $l = [Math]::Cbrt(0.4122214708*$r + 0.5363325363*$g + 0.0514459929*$b)
    $m = [Math]::Cbrt(0.2119034982*$r + 0.6806995451*$g + 0.1073969566*$b)
    $s = [Math]::Cbrt(0.0883024619*$r + 0.2817188376*$g + 0.6299787005*$b)
    @((0.2104542553*$l + 0.793617785*$m - 0.0040720468*$s),
      (1.9779984951*$l - 2.428592205*$m + 0.4505937099*$s),
      (0.0259040371*$l + 0.7827717662*$m - 0.808675766*$s))
}
function Get-DeltaE100($a,$b) {
    100*[Math]::Sqrt([Math]::Pow($a[0]-$b[0],2)+[Math]::Pow($a[1]-$b[1],2)+[Math]::Pow($a[2]-$b[2],2))
}
function Measure-ChartTile($src,$map,$level,[int]$x0,[int]$y0) {
    $color = $src.GetPixel($x0,$y0)
    $target = ConvertTo-OKLab @($linear[$color.R],$linear[$color.G],$linear[$color.B])
    $hist = @{}
    $quad = [int[]]::new(4)
    for ($y=$y0; $y -lt $y0+64; $y++) {
        for ($x=$x0; $x -lt $x0+64; $x++) {
            if ($src.GetPixel($x,$y).ToArgb() -ne $color.ToArgb()) { throw "Non-flat chart tile at $x,$y" }
            $quad[0] = $map.GetPixel(2*$x,2*$y).ToArgb() -band 0xFFFFFF
            $quad[1] = $map.GetPixel(2*$x+1,2*$y).ToArgb() -band 0xFFFFFF
            $quad[2] = $map.GetPixel(2*$x,2*$y+1).ToArgb() -band 0xFFFFFF
            $quad[3] = $map.GetPixel(2*$x+1,2*$y+1).ToArgb() -band 0xFFFFFF
            [Array]::Sort($quad)
            $key = '#{0:X6} #{1:X6} #{2:X6} #{3:X6}' -f $quad[0],$quad[1],$quad[2],$quad[3]
            $hist[$key]++
        }
    }
    $keys = [string[]]$hist.Keys
    [Array]::Sort($keys,[StringComparer]::Ordinal)
    $avg = [double[]]::new(3)
    $frequency = 0
    $meanDE = 0.0
    foreach ($key in $keys) {
        $n = $hist[$key]
        if ($n -gt $frequency) { $frequency=$n; $mode=$key }
        $rgb = [double[]]::new(3)
        foreach ($hex in $key.Split(' ')) {
            foreach ($i in 0..2) { $rgb[$i] += $linear[[Convert]::ToInt32($hex.Substring(1+2*$i,2),16)]/4 }
        }
        foreach ($i in 0..2) { $avg[$i] += $rgb[$i]*$n/4096 }
        $meanDE += (Get-DeltaE100 $target (ConvertTo-OKLab $rgb))*$n/4096
    }
    $actual = ConvertTo-OKLab $avg
    $ct = [Math]::Sqrt($target[1]*$target[1]+$target[2]*$target[2])
    $ca = [Math]::Sqrt($actual[1]*$actual[1]+$actual[2]*$actual[2])
    $dh = if ($ct -ge 0.003 -and $ca -ge 0.003) {
        $angle = [Math]::Atan2($actual[2],$actual[1])-[Math]::Atan2($target[2],$target[1])
        (($angle*180/[Math]::PI+540)%360)-180
    }
    [pscustomobject]@{
        level=$level; target='#{0:X6}' -f ($color.ToArgb() -band 0xFFFFFF); average=Get-MeanHex $avg
        linear_r=$avg[0]; linear_g=$avg[1]; linear_b=$avg[2]
        dL=$actual[0]-$target[0]; dC=$ca-$ct; dh=$dh; de_x100=Get-DeltaE100 $target $actual
        mean_de_x100=$meanDE; mode_rgb=$mode; frequency=$frequency; frequency_pct=100*$frequency/4096
    }
}

$colors = [Collections.Generic.List[object]]::new()
$rows = foreach ($level in $Levels) {
    foreach ($image in $Images) {
        $path = Join-Path $Root $level $image
        if ($level -eq 'adaptive' -and (Split-Path $Root -Leaf) -eq 'v04') {
            $path = Join-Path (Split-Path -Parent $Root) $level $image
        }
        $report = Get-Content -Raw -LiteralPath (Join-Path $path report.json) | ConvertFrom-Json
        $raw = & $Metrics image $path
        if ($LASTEXITCODE) { throw "Image metrics failed for $path" }
        $stats = ($raw | ConvertFrom-Json -AsHashtable).image
        if ($report.mode -ne '1:4' -or $report.replayed_pixels -ne 4*$stats.groups) {
            throw "Unexpected report dimensions or mode in $path"
        }
        $row = [ordered]@{level=$level; image=$image; backend=$report.backend; quality=$report.quality
            tone_mismatches=$report.tone_mismatches; replayed_pixels=$report.replayed_pixels}
        foreach ($key in $stats.Keys) { $row.Add($key,$stats[$key]) }
        [pscustomobject]$row
        if ($image -ne 'chart') { continue }
        $src = [Drawing.Bitmap]::new((Join-Path $path original.png))
        $map = [Drawing.Bitmap]::new((Join-Path $path map.png))
        try {
            if ($src.Width -ne 384 -or $src.Height -ne 128) { throw "Expected a 384x128 chart in $path" }
            foreach ($y in 0,64) {
                foreach ($x in 0,64,128,192,256,320) {
                    $colors.Add((Measure-ChartTile $src $map $level $x $y))
                }
            }
        } finally { $src.Dispose(); $map.Dispose() }
    }
}
New-Item -ItemType Directory -Path $Out -Force | Out-Null
$rows | Export-Csv -LiteralPath (Join-Path $Out metrics.csv) -NoTypeInformation -Encoding utf8NoBOM
& (Join-Path $PSScriptRoot scores.ps1) -Directory $Out
if ($colors.Count) {
    $colors | Export-Csv -LiteralPath (Join-Path $Out colors.csv) -NoTypeInformation -Encoding utf8NoBOM
}
