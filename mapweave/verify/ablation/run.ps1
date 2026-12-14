#requires -Version 7.0
# Rebuild an interactive comparison locally; generated art is not source code.
param(
    [Parameter(Mandatory)][string]$Out,
    [string]$Engine=(Join-Path $PSScriptRoot '../../target/release/mapweave.exe'),
    [string]$Metrics=(Join-Path $PSScriptRoot '../metrics/target/release/mapweave-metrics.exe'),
    [int]$Threads=0
)
$ErrorActionPreference='Stop'
$Engine=(Resolve-Path -LiteralPath $Engine).Path
$Metrics=(Resolve-Path -LiteralPath $Metrics).Path
if(Test-Path -LiteralPath $Out){throw 'Choose a new output directory.'}
$Out=(New-Item -ItemType Directory -Path $Out).FullName
& $Metrics chart "$Out/gradient.png"
if($LASTEXITCODE){throw 'Could not generate the gradient.'}
& $Metrics warmchart "$Out/warm.png"
if($LASTEXITCODE){throw 'Could not generate the warm chart.'}
$inputs=[ordered]@{
    chart="$PSScriptRoot/highlights.png"
    warm="$Out/warm.png"
    gradient="$Out/gradient.png"
    fuji="$PSScriptRoot/../../ui/demo/original.png"
}
foreach($family in 'adaptive','v05','v04'){
    $levels=if($family -eq 'adaptive'){'adaptive'}else{'100','50','25','10','0'}
    foreach($level in $levels){
        $path=if($family -eq 'v04'){"$Out/v04/$level"}else{"$Out/$level"}
        $extra=@()
        if($family -ne 'adaptive'){$extra+=@('--ablate',$level)}
        if($family -eq 'v04'){$extra+='--baseline04'}
        foreach($name in $inputs.Keys){
            & $Engine ($inputs[$name]) --out "$path/$name" --mode 1:4 --height 32 --threads $Threads --backend cpu --accuracy 0.70 --quality high @extra
            if($LASTEXITCODE){throw "Generation failed: $family/$level/$name"}
        }
    }
}
foreach($dir in $Out,"$Out/v04"){
    & "$PSScriptRoot/measure.ps1" -Metrics $Metrics -Root $dir -Out $dir
}
Copy-Item -LiteralPath "$PSScriptRoot/viewer.template.html" -Destination "$Out/index.html"
Write-Output "$Out/index.html"
