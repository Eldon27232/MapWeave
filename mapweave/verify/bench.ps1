#requires -Version 7.0
# SPDX-License-Identifier: GPL-3.0-only
# Alternating end-to-end runs. No uploads. Keep the output private if the image is private.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Image,
    [Parameter(Mandatory)][string]$Out,
    [string]$Engine=(Join-Path $PSScriptRoot '../target/release/mapweave.exe'),
    [string]$Baseline,
    [ValidateRange(1,20)][int]$Runs=3,
    [ValidateRange(1,384)][int]$Height=128,
    [ValidateRange(1,512)][int]$Threads=6,
    [ValidateSet('cpu','vulkan')][string]$Backend='cpu',
    [switch]$Split
)
$ErrorActionPreference='Stop'
$Image=(Resolve-Path -LiteralPath $Image).Path
$engines=[ordered]@{}
if($Baseline){ $engines['baseline']=(Resolve-Path -LiteralPath $Baseline).Path }
$engines['candidate']=(Resolve-Path -LiteralPath $Engine).Path
if(Test-Path -LiteralPath $Out){throw 'Use a new output directory.'}
$Out=(New-Item -ItemType Directory -Path $Out).FullName
$columns=foreach($round in 1..$Runs){
    $order=@($engines.Keys)
    if($round % 2 -eq 0){[Array]::Reverse($order)}
    foreach($key in $order){
        $target=Join-Path $Out "$key-$round"
        $options=@($Image,'--mode','1:4','--quality','high','--accuracy','0.70','--height',$Height,
                   '--threads',$Threads,'--backend',$Backend,'--studio','--out',$target)
        if($Split){$options+='--split'}
        $psi=[Diagnostics.ProcessStartInfo]::new()
        $psi.FileName=$engines[$key]
        $psi.UseShellExecute=$false
        $psi.CreateNoWindow=$true
        $psi.RedirectStandardOutput=$psi.RedirectStandardError=$true
        $psi.StandardOutputEncoding=$psi.StandardErrorEncoding=[Text.UTF8Encoding]::new($false)
        foreach($arg in $options){$psi.ArgumentList.Add([string]$arg)}
        $timer=[Diagnostics.Stopwatch]::StartNew()
        $p=[Diagnostics.Process]::Start($psi)
        try {
            $stdout=$p.StandardOutput.ReadToEndAsync()
            $stderr=$p.StandardError.ReadToEndAsync()
            if($IsWindows -and !$p.HasExited){
                try{$p.PriorityClass='BelowNormal'}catch{if(!$p.HasExited){Write-Warning $_}}
            }
            $peak=0L
            while(!$p.WaitForExit(100)){
                $p.Refresh()
                if(!$p.HasExited){$peak=[math]::Max($peak,$p.PeakWorkingSet64)}
            }
            $timer.Stop()
            $cpu=$p.TotalProcessorTime.TotalSeconds
            $stdout.Result,$stderr.Result | Set-Content -Encoding utf8NoBOM -LiteralPath "$target.log"
            if($p.ExitCode){throw "Generation failed; see $target.log"}
        } finally {$p.Dispose()}
        $r=Get-Content -Raw -LiteralPath "$target/report.json"|ConvertFrom-Json
        if($r.tone_mismatches -ne 0 -or $r.replayed_pixels -ne $r.map_pixels[0]*$r.map_pixels[1] -or
           $r.backend -ne $Backend -or $r.mode -ne '1:4'){throw "Invalid run; see $target/report.json"}
        $sample=[pscustomobject][ordered]@{
            Run=$round; Engine=$key; Version=$r.generator_version; Backend=$r.backend
            WallSec=[math]::Round($timer.Elapsed.TotalSeconds,4); CpuSec=$cpu
            EngineSec=$r.seconds.total; RefineSec=$r.seconds.refine; ExportSec=$r.seconds.export
            PeakWorkingSetMiB=[math]::Round($peak/1MB,2); MapBytes=(Get-Item "$target/map.png").Length
            Pixels=$r.replayed_pixels; WetLeaves=$r.waterlogged_leaves; MeanError=$r.mean_oklab_distance_x100
            PixelFileSHA256=(Get-FileHash "$target/map.png" -Algorithm SHA256).Hash
        }
        Write-Host "$key $round  $($sample.WallSec)s wall; $cpu CPU seconds; $($sample.MeanError) ΔOK × 100"
        $sample
    }
}
$columns|Export-Csv -LiteralPath "$Out/runs.csv" -NoTypeInformation -Encoding utf8NoBOM
foreach($key in $engines.Keys){
    $rows=@($columns|Where-Object Engine -eq $key)
    if(@($rows.PixelFileSHA256|Select-Object -Unique).Count -ne 1){
        Write-Warning "$key generated different PNGs between runs. Compare decoded pixels before interpreting timings."
    }
}
$columns
