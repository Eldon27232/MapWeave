# Run from any directory using PowerShell 7. Output must be a new directory.
param(
  [Parameter(Mandatory)][string]$Out,
  [ValidateSet("fast","high","legacy")][string]$Quality="high",
  [string]$Engine,
  [string]$Tool=(Join-Path $PSScriptRoot 'target/release/mapweave-metrics.exe'),
  [string]$InputImage=(Join-Path $PSScriptRoot '../../ui/demo/original.png'),
  [ValidateSet("vulkan","cpu")][string]$Backend="cpu"
)
$ErrorActionPreference='Stop'
if(!$Engine) {
    $Engine=Join-Path $PSScriptRoot '../../target/release/mapweave.exe'
    if(!(Test-Path -LiteralPath $Engine)){ $Engine=Join-Path $PSScriptRoot '../../mapweave.exe' }
}
if(!(Test-Path -LiteralPath $Engine)){throw 'Compile the engine or supply -Engine.'}
if(!(Test-Path -LiteralPath $Tool)){throw 'Compile the metrics CLI or supply -Tool.'}
if(Test-Path -LiteralPath $Out){throw "Use a fresh output directory: $Out"}
New-Item -Path $Out -ItemType Directory | Out-Null
$probe=Join-Path $Out 'probe.png'
& $Tool chart $probe
if($LASTEXITCODE){throw 'Chart generation failed'}
$warm=Join-Path $Out 'warm.png'
& $Tool warmchart $warm
if($LASTEXITCODE){throw 'Warm chart generation failed'}
$params=@('--mode','1:4','--height','32','--accuracy','0.70','--cost-weight','0','--backend',$Backend,'--distances','none')
if($Quality -ne 'legacy'){$params+=@('--quality',$Quality)}
$results=[ordered]@{quality=$Quality;backend=$Backend;source_sha256=(Get-FileHash $InputImage).Hash;probe_sha256=(Get-FileHash $probe).Hash;warm_sha256=(Get-FileHash $warm).Hash}
$sources=[ordered]@{probe=$probe;image=$InputImage;warm=$warm}
foreach ($key in $sources.Keys) {
  $path=$sources[$key]
  $folder=Join-Path $Out $key
  & $Engine $path @params --out $folder
  if ($LASTEXITCODE){throw "$key rendering failed"}
  $op=if($key -eq 'probe'){'probe'}else{'image'}
  $json=& $Tool $op $folder
  if ($LASTEXITCODE){throw "$key measurement failed"}
  $measure=$json | ConvertFrom-Json -AsHashtable
  if($key -eq 'warm'){$results.warm=$measure.image}
  else{foreach ($name in $measure.Keys){$results[$name]=$measure[$name]}}
}
$results|ConvertTo-Json -Depth 6|Set-Content -Encoding utf8 (Join-Path $Out 'metrics.json')
function Format-Metric($value) { if ($null -ne $value){ [Math]::Round([double]$value,3) } }
foreach($name in 'flat','ramp','detail','image','warm'){
  $entry=$results[$name]
  [pscustomobject]@{Set=$name;Peak=(Format-Metric $entry.peak_non_dc_x100);Check=(Format-Metric $entry.checker_period2_x100);Stripe=(Format-Metric $entry.stripe_period2_x100);JumpPct=(Format-Metric $entry.adjacent_L_jump_gt15_pct);HiPct=(Format-Metric $entry.chip_L_range_gt20_pct);AB=(Format-Metric $entry.low_frequency_ab_rms_x100);Delta=(Format-Metric $entry.oklab_mean_x100);Gain=if($null -ne $entry.edge_gain){(Format-Metric $entry.edge_gain)}}
}
