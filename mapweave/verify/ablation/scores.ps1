# SPDX-License-Identifier: GPL-3.0-only
param([string]$Directory=$PSScriptRoot)
$ErrorActionPreference='Stop'
$version=if ((Split-Path (Resolve-Path -LiteralPath $Directory).Path -Leaf) -eq 'v04'){'0.4'}else{'0.5'}
$items=[ordered]@{}
foreach($r in (Import-Csv -LiteralPath (Join-Path $Directory metrics.csv))){
    $items["$($r.level)/$($r.image)"]=@([double]$r.oklab_mean_x100,[double]$r.adjacent_L_jump_gt15_pct)
}
"window.scores ||= {}; window.scores['$version'] = $($items|ConvertTo-Json -Compress);" | Set-Content -Encoding utf8NoBOM -LiteralPath (Join-Path $Directory 'scores.js')
