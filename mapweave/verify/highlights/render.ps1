#requires -Version 7.0
# SPDX-License-Identifier: GPL-3.0-only
# Run after producing data.json and oracle.json in this directory.
param([string]$Directory = $PSScriptRoot)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 3
$inv = [Globalization.CultureInfo]::InvariantCulture
$data = Get-Content -LiteralPath (Join-Path $Directory data.json) -Raw -Encoding utf8 | ConvertFrom-Json -AsHashtable -Depth 64
$oracle = Get-Content -LiteralPath (Join-Path $Directory oracle.json) -Raw -Encoding utf8 | ConvertFrom-Json -AsHashtable -Depth 64
$stages = [ordered]@{ old_init='0.4 初排'; old='0.4 终图'; init='0.5 初排'; final='0.5 终图'; adaptive_init='0.6 初排'; adaptive_final='0.6 终图' }
$terms = [ordered]@{ anchor='目标锚定'; noise='子像素噪声'; cost='材料'; edges='邻边'; spatial='空间'; dc='低频 DC'; checker='棋盘'; total='总损失' }

function Format-Value($n, [string]$format='0.000') {
    if ($null -eq $n) { return '<span class="na" title="null">—</span>' }
    return ([double]$n).ToString($format,$inv)
}
function Color-Hex([string]$value) {
    if ($value -notmatch '^#[0-9A-Fa-f]{6}$') { throw "Invalid sRGB $value" }
    return $value.ToUpperInvariant()
}
function Swatch($value) {
    $hex = Color-Hex $value
    return '<span class="swatch"><i style="background:'+$hex+'"></i><code>'+$hex+'</code></span>'
}
function Show-Quad($entry) {
    if ($entry.colors.Count -ne 4 -or $entry.codes.Count -ne 4) { throw 'Expected 4 colors and 4 palette IDs.' }
    $tiles = foreach ($i in 0..3) {
        $hex = Color-Hex $entry.colors[$i]
        '<i style="background:'+$hex+'" title="'+$hex+'"></i>'
    }
    $cells = foreach ($i in 0..3) {
        '<span>'+ (Swatch $entry.colors[$i]) +'<small>· '+[int]$entry.codes[$i]+'</small></span>'
    }
    return '<div class="quad"><div class="tiles">'+($tiles -join '')+'</div><div class="codes">'+($cells -join '')+'</div></div>'
}
function Column-Bound($entry) {
    return '<span class="bound">'+(Swatch $entry.mixed)+'<small>ΔE '+(Format-Value $entry.de_x100)+'</small></span>'
}
function Column-Output($entry) {
    return '<span class="actual">'+(Swatch $entry.mixed)+(Swatch $entry.average)+'<code>'+(Format-Value $entry.de_x100)+'</code></span>'
}

# Derive per-combination deltas from the four unrounded linear samples.
# No quantization or spatial filtering is applied to the measured results.
function Quad-Lab($entry) {
    $rgb = [double[]]::new(3)
    foreach ($color in $entry.colors) {
        $hex = Color-Hex $color
        foreach ($j in 0..2) {
            $v = [Convert]::ToInt32($hex.Substring(1+2*$j,2),16)/255.0
            if ($v -le 0.04045) { $rgb[$j] += ($v/12.92)/4 }
            else { $rgb[$j] += [Math]::Pow(($v+0.055)/1.055,2.4)/4 }
        }
    }
    $r,$g,$b = $rgb
    $l = [Math]::Cbrt(0.4122214708*$r + 0.5363325363*$g + 0.0514459929*$b)
    $m = [Math]::Cbrt(0.2119034982*$r + 0.6806995451*$g + 0.1073969566*$b)
    $s = [Math]::Cbrt(0.0883024619*$r + 0.2817188376*$g + 0.6299787005*$b)
    return @((0.2104542553*$l + 0.793617785*$m - 0.0040720468*$s),
             (1.9779984951*$l - 2.428592205*$m + 0.4505937099*$s),
             (0.0259040371*$l + 0.7827717662*$m - 0.808675766*$s))
}
function Lab-Difference($target,$value) {
    $ct = [Math]::Sqrt($target[1]*$target[1] + $target[2]*$target[2])
    $cv = [Math]::Sqrt($value[1]*$value[1] + $value[2]*$value[2])
    $dh = $null
    if ($ct -ge 0.003 -and $cv -ge 0.003) {
        $angle = [Math]::Atan2($value[2],$value[1]) - [Math]::Atan2($target[2],$target[1])
        $dh = (($angle*180/[Math]::PI+540)%360)-180
    }
    return @{ dL=$value[0]-$target[0]; da=$value[1]-$target[1]; db=$value[2]-$target[2]; dC=$cv-$ct; dh=$dh }
}
function Difference-Cells($entry) {
    $values = foreach ($key in 'dL','da','db','dC','dh') {
        $format = if ($key -eq 'dh') { '+0.00°;-0.00°;0.00°' } else { '+0.00000;-0.00000;0.00000' }
        '<td>'+(Format-Value $entry[$key] $format)+'</td>'
    }
    return $values -join ''
}
function Loss-Cells($entry) {
    $values = foreach ($key in $terms.Keys) {
        $n = [double]$entry[$key]
        $format = if ($n -eq 0) { '0' } elseif ([Math]::Abs($n) -lt 0.00001) { '0.0000E+0' } else { '0.0000000' }
        '<td title="'+$n.ToString('R',$inv)+'">'+(Format-Value $n $format)+'</td>'
    }
    return $values -join ''
}

$byTarget = @{}
foreach ($o in $oracle.targets) { $byTarget.Add((Color-Hex $o.target), $o) }
if ($data.targets.Count -ne $byTarget.Count) { throw 'Target counts differ between data.json and oracle.json.' }
$lossHead = ($terms.Values | ForEach-Object { '<th>'+$_+'</th>' }) -join ''
$dHead = '<th>ΔL</th><th>Δa</th><th>Δb</th><th>ΔC</th><th>Δh</th>'
$threshold = $oracle.thresholds
$newThreshold = $oracle.thresholds_v05
$forced = [ordered]@{global='无限制'; limited='0.4 受限'; v05='0.5 受限'}
$versions = [ordered]@{v04='0.4'; v05='0.5'; v06='0.6'}
$chromatic = @()
$index = 0
$rows = foreach ($row in $data.targets) {
    $index++
    $target = Color-Hex $row.target
    if (!$byTarget.ContainsKey($target)) { throw "Missing or duplicate target $target" }
    $o = $byTarget[$target]
    $byTarget.Remove($target)
    $name = [Net.WebUtility]::HtmlEncode($row.name)
    $s = @{}
    foreach ($entry in $row.stages) { $s.Add($entry.id,$entry) }
    $single = @{}
    foreach ($entry in $row.single) { $single.Add($entry.id,$entry) }
    if ([Math]::Sqrt([Math]::Pow($o.target_oklab[1],2)+[Math]::Pow($o.target_oklab[2],2)) -ge 0.003) {
        $chromatic += $s
    }
    $bounds = [ordered]@{'单色参照'=$o.single; '无反差限制'=$o.global; '0.4 反差限制'=$o.limited; '0.5 高光限制'=$row.exact; '0.6 安全上限'=$row.adaptive_exact}
    $boundRows = foreach ($key in $bounds.Keys) {
        $b = $bounds[$key]
        $difference = Lab-Difference $o.target_oklab (Quad-Lab $b)
        '<tr><th scope="row">'+$key+'</th><td>'+(Show-Quad $b)+'</td><td>'+(Swatch $b.mixed)+'</td><td>'+(Format-Value $b.de_x100)+'</td>'+(Difference-Cells $difference)+'</tr>'
    }
    $stageRows = foreach ($id in $stages.Keys) {
        if (!$s.ContainsKey($id) -or !$single.ContainsKey($id)) { throw "Missing stage $target $id" }
        $a = $s[$id]
        $freq = (Format-Value $a.frequency '#,0')+' / '+(Format-Value $a.groups '#,0')
        '<tr><th scope="row">'+$stages[$id]+'</th><td>'+(Show-Quad $a)+'<small>此排列出现 '+(Format-Value $a.oriented_count '#,0')+' 次</small></td><td>'+(Swatch $a.mixed)+'<small>'+$freq+'</small></td><td>'+(Swatch $a.average)+'</td><td>'+(Format-Value $a.de_x100)+'</td><td>'+(Format-Value $a.mean_de_x100)+'</td>'+(Difference-Cells $a)+'</tr>'
    }
    $singleRows = foreach ($id in $stages.Keys) {
        $a = $single[$id]
        '<tr><th scope="row">'+$stages[$id]+'</th><td>'+(Show-Quad $a)+'</td><td>'+(Swatch $a.mixed)+'</td><td>'+(Format-Value $a.de_x100)+'</td>'+(Difference-Cells $a)+'</tr>'
    }
    $lossRows = foreach ($id in $stages.Keys) {
        '<tr><th scope="row">'+$stages[$id]+' · 单像素</th>'+(Loss-Cells $single[$id].loss)+'</tr>'
        '<tr><th scope="row">'+$stages[$id]+' · 色块</th>'+(Loss-Cells $s[$id].loss)+'</tr>'
    }
    $fixedRows = foreach ($key in $forced.Keys) {
        $candidate = $o[$key]
        foreach ($v in $versions.Keys) {
            $cf = $row.counterfactual[$v][$key]
            if (($cf.codes -join ',') -ne ($candidate.codes -join ',')) { throw "Order changed for $target $key $v" }
            $allowed = if ($v -eq 'v04') {
                $candidate.max_pair_de -le $threshold.max_pair_de -and $candidate.max_edge_dL -le $threshold.max_edge_dL -and $candidate.max_diagonal_dL -le $threshold.max_diagonal_dL
            } elseif ($v -eq 'v06') {
                $candidate.max_pair_de -le 0.45 -and $candidate.L_span -le 0.35
            } else {
                $candidate.max_pair_de -le $newThreshold.max_pair_de -and $candidate.L_span -le $newThreshold.max_L_span -and ($candidate.L_rms * $candidate.L_rms) -le $newThreshold.max_L_variance
            }
            $gate = if ($allowed) { '符合' } else { '<b>淘汰</b>' }
            '<tr class="fixed"><th scope="row">'+$forced[$key]+'<small>'+($cf.codes -join ' ')+'</small></th><td>'+(Swatch $cf.mixed)+'</td><td>'+$versions[$v]+'</td><td>'+$gate+'</td>'+(Loss-Cells $cf.loss)+'</tr>'
        }
    }
    $bin = if ($row.old_retained) { '保留' } else { '未保留' }
    $pair = if ($row.old_pair_hit) { '命中' } else { '未命中' }
    $hit = if ($row.old_index_hit) { '命中' } else { '未命中' }
    $rank = if ($null -ne $row.old_rank) { '第 '+[int]$row.old_rank+' 位' } else { '无排名' }
    $partner = if ($null -ne $row['partner']) {
        (Swatch $row.partner.mixed)+'　计划占比 '+(Format-Value $row.partner_probability '0.00%')
    } else { '无' }
    $lab = ($o.target_oklab | ForEach-Object { Format-Value $_ '0.00000' }) -join '　'
    @"
<details id="sample-$index"$(if ($index -eq 1) { ' open' })>
<summary>
  <span class="label"><b>$name</b>$(Swatch $target)</span>
  $(Column-Bound $o.global)$(Column-Bound $row.exact)$(Column-Bound $row.adaptive_exact)
  $(Column-Output $s.old)$(Column-Output $s.adaptive_final)
</summary>
<section>
<div class="lead"><strong>$name　$target</strong><span>目标 OKLab　<code>$lab</code></span></div>
<h3>单组理论对照</h3>
<table><thead><tr><th>组合条件</th><th>2 × 2 子像素与地图色码</th><th>混色</th><th>ΔE</th>$dHead</tr></thead><tbody>
$($boundRows -join [Environment]::NewLine)
</tbody></table>
<p>0.4 受限最优组合在旧分桶中$bin，四元组近邻$hit（$rank），独立的色对近邻$pair。命中按四个色码匹配，无需顺序一致。</p>
<div class="lead plan"><span>0.5 候选评分首位　$(Swatch $row.nearest_scored.mixed)</span><span>配合混色　$partner</span><span>邻边亮度预算　$(Format-Value $row.budget '0.00000')</span></div>
<h3>单像素实测 · 独立 1 × 1 输入，仅一组</h3>
<table class="single"><thead><tr><th>阶段</th><th>实际子像素与地图色码</th><th>混色</th><th>ΔE</th>$dHead</tr></thead><tbody>
$($singleRows -join [Environment]::NewLine)
</tbody></table>
<h3>色块实测 · 同一张色卡中的 64 × 64 区域，共 4,096 组</h3>
<table><thead><tr><th>阶段</th><th>代表组的子像素与地图色码</th><th>众数及次数</th><th>整片均色</th><th>均色 ΔE</th><th>平均组 ΔE</th>$dHead</tr></thead><tbody>
$($stageRows -join [Environment]::NewLine)
</tbody></table>
<h3>实际损失 · 单像素与色块的每组平均</h3>
<table class="loss"><thead><tr><th>阶段</th>$lossHead</tr></thead><tbody>
$($lossRows -join [Environment]::NewLine)
</tbody></table>
<p>空间、低频 DC、棋盘项按局部 e·Ke 分摊，可能为负。三版的邻边损失和反差准入条件不同，总损失只在同一版本内比较。指向损失数值可查看未格式化读数。</p>
<h3>反事实诊断 · 固定单组排列，分别套用三版损失函数</h3>
<p>每对行采用相同的四个地图色码及顺序。门限列仅检查该排列是否符合对应版本的单组反差限制。标为“淘汰”的排列仍强制计算损失，结果仅供诊断，不能据此认定求解器会选用它。</p>
<table class="loss forced"><thead><tr><th>理论组合及色码</th><th>混色</th><th>版本</th><th>门限</th>$lossHead</tr></thead><tbody>
$($fixedRows -join [Environment]::NewLine)
</tbody></table>
</section>
</details>
"@
}
$toneRows = foreach ($id in $stages.Keys) {
    $dc = @($chromatic | ForEach-Object { [Math]::Abs($_[$id].dC) })
    $dh = @($chromatic | ForEach-Object { if ($null -ne $_[$id].dh) { [Math]::Abs($_[$id].dh) } })
    $hMean = if ($dh.Count) { ($dh | Measure-Object -Average).Average }
    '<tr><th scope="row">'+$stages[$id]+'</th><td>'+(Format-Value ($dc | Measure-Object -Average).Average '0.00000')+'</td><td>'+(Format-Value $hMean '0.00°')+'</td><td>'+$dh.Count+' / '+$dc.Count+'</td></tr>'
}
$html = @"
<!doctype html>
<html lang="zh-CN">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>MapWeave · 高光色追踪</title>
<style>
:root{color-scheme:dark;--bg:#101316;--sheet:#191e22;--bar:#22292e;--line:#374047;--text:#edf3f7;--muted:#aebac3;--mint:#81dfbe}
*{box-sizing:border-box}
body{margin:0 auto;max-width:1650px;padding:27px 26px 36px;color:var(--text);background:var(--bg);font:14px/1.6 "Segoe UI","Microsoft YaHei UI",sans-serif}
header,.lead{display:flex;gap:12px 26px;flex-wrap:wrap;align-items:center}
header{justify-content:space-between}
h1,h3,p{margin:0}
h1{font-size:21px;letter-spacing:.2px}
h1 em{font-style:normal;color:var(--mint);margin-right:14px}
h3{font-size:15px;font-weight:600;margin:20px 0 9px}
p,small,.lead span,header span{color:var(--muted)}
p{font-size:13px;line-height:1.85;margin-top:8px}
a{color:var(--mint);text-underline-offset:3px}
nav{margin:13px 0;display:grid;grid-template-columns:auto 1fr;gap:5px 22px;font-size:13px}
nav div{display:flex;flex-wrap:wrap;gap:4px 21px}
.plan{margin-top:9px}
.plan .swatch{vertical-align:middle}
.forced b{color:#ffc793}
th small{display:block;color:var(--muted);font:12px/1.6 Consolas,monospace}
.tone{max-width:710px}
code,td{font:13px/1.45 Consolas,"Lucida Console",monospace;font-variant-numeric:tabular-nums;white-space:nowrap}
button{color:var(--mint);background:var(--bar);border:1px solid #48585a;border-radius:6px;padding:6px 14px;margin-left:14px;font:inherit;cursor:pointer}
main{overflow-x:auto;margin-top:18px;border:1px solid var(--line);border-radius:10px;background:var(--sheet)}
.wrap{min-width:1170px}
.head,summary{display:grid;grid-template-columns:1.23fr repeat(3,1fr) 2.66fr 2.66fr;align-items:stretch}
.head{background:var(--bar);font-size:13px;color:#d6e1e5}
.head>span,summary>span{display:flex;flex-direction:column;justify-content:center;gap:4px;padding:10px 13px}
.head small{font-size:12px}
.head>span:first-child,.head>span:nth-child(5),summary>span:first-child,summary>span:nth-child(5){padding-left:19px}
.head>span:nth-child(n+5),summary>span:nth-child(n+5){border-left:1px solid var(--line)}
details{border-top:1px solid var(--line)}
summary{cursor:pointer;list-style:none}
summary::-webkit-details-marker{display:none}
summary:focus-visible{outline:2px solid var(--mint);outline-offset:-2px}
summary:hover,details[open]>summary{background:#23322f}
.label b{font-size:13px;font-weight:600}
.label b:before{content:'▸';padding-right:7px;color:var(--mint)}
details[open] .label b:before{content:'▾'}
.swatch{display:inline-flex;align-items:center;gap:7px;white-space:nowrap}
.swatch i{width:24px;height:24px;border-radius:5px;border:1px solid #ffffff21;flex:none}
.bound small{font-size:12px;font-variant-numeric:tabular-nums}
summary>.actual,.sub{display:grid;align-items:center;grid-template-columns:1fr 1fr .65fr;gap:5px}
.actual .swatch{padding:5px 0}
.actual .swatch i{width:28px;height:34px}
.sub{color:var(--muted);font-size:12px}
.actual>code,.sub span:last-child{text-align:right}
section{background:#12171b;padding:18px 22px 20px}
.lead{font-size:13px}
.lead strong{color:var(--mint)}
table{width:100%;border-collapse:collapse;border:1px solid var(--line);font-size:13px;background:var(--sheet)}
th,td{padding:8px 7px;border-bottom:1px solid #30383d;text-align:right}
th{font-weight:500;white-space:nowrap}
th:first-child,table:not(.loss) :is(th,td):nth-child(2){text-align:left;padding-left:12px}
table :is(th,td):last-child{padding-right:12px}
thead{background:var(--bar);color:var(--muted)}
tbody tr:nth-child(3),.loss tbody tr:nth-child(2n+3){border-top:2px solid #455057}
tbody tr:hover{background:#252d32}
td small{display:block;font-size:11px}
.quad{display:flex;align-items:center;gap:9px}
.tiles,.codes{display:grid;grid-template-columns:repeat(2,auto)}
.tiles{width:40px;height:40px;border-radius:4px;overflow:hidden}
.codes{gap:2px 12px}
.codes>span{display:flex;align-items:center;gap:4px}
.codes i{display:none}
.codes small{display:inline}
.na{color:var(--muted)}
footer{margin-top:17px}
@media(max-width:900px){body{padding:15px}h1{font-size:18px}}
@media print{:root{color-scheme:light;--bg:white;--sheet:white;--text:#101316;--bar:#f1f4f5;--line:#c2c7cb;--muted:#34424c;--mint:#136354}body{padding:0;zoom:.73;print-color-adjust:exact}button{display:none}main{overflow:visible}details[open]{break-before:page}table{break-inside:avoid}}
</style>
<header>
<h1><em>MapWeave</em>高光色追踪 · 0.4、0.5 与 0.6 自适应实测</h1>
<div><span>1:4　高质量 CPU　精度 0.70　32 层上限　全色盘　成本权重 0</span><button type="button" id="toggle">全部展开</button></div>
</header>
<nav aria-label="原始记录">
<strong>诊断数据</strong><div><a href="losses.csv">阶段损失 CSV</a><a href="combinations.csv">全部排列 CSV</a><a href="data.json">实测及反事实 JSON</a><a href="oracle.json">单组穷举 JSON</a></div>
</nav>
<p>三版使用同一张 384 × 128 输入色卡，每个色块含 64 × 64 个原图像素。另将每种颜色单独作为 1 × 1 输入。点击任一行，查看候选检索、初排、终图和损失。色块与十六进制数均为 sRGB，ΔE 为 OKLab 欧氏距离乘 100。</p>
<p>理论列仅比较一个 2 × 2 组，不含跨组、三维高度和构图限制。实际列的众数是最常见的混色 RGB，均色取整片原始地图像素的线性光平均。实际列 ΔE 比较该均色与输入目标。</p>
<main><div class="wrap">
<div class="head">
<span>输入目标<small>展开查看详情</small></span>
<span>理论最小误差<small>无反差限制</small></span>
<span>0.5 精确近邻<small>高光受限</small></span>
<span>0.6 精确近邻<small>极端反差受限</small></span>
<span>0.4 终图<span class="sub"><span>众数 RGB</span><span>均色 RGB</span><span>ΔE</span></span></span>
<span>0.6 终图<span class="sub"><span>众数 RGB</span><span>均色 RGB</span><span>ΔE</span></span></span>
</div>
$($rows -join [Environment]::NewLine)
</div></main>
<footer>
<h3>有色样本 · $($chromatic.Count) 个色块的平均绝对偏差</h3>
<table class="loss tone"><thead><tr><th>阶段</th><th>平均 |ΔC|</th><th>平均 |Δh|</th><th>有效色相样本</th></tr></thead><tbody>
$($toneRows -join [Environment]::NewLine)
</tbody></table>
<p>每个色块按整片均色计一次。排除目标色度低于 0.003 的中性对照。色相偏差为空的样本只参与色度统计。</p>
<h3>读数口径</h3>
<p>色盘含 $($oracle.palette_size) 色。允许重复选色的无序四元组共 $(Format-Value $oracle.total '#,0') 个。0.4 有 $(Format-Value $oracle.compatible '#,0') 个至少存在一种排列满足反差限制，任意两色 OKLab 距离 ≤ $($threshold.max_pair_de)，共边 |ΔL| ≤ $($threshold.max_edge_dL)，对角 |ΔL| ≤ $($threshold.max_diagonal_dL)。旧索引分桶后保留 $(Format-Value $data.retained_bins '#,0') 项。</p>
<p>0.5 高光条件下有 $(Format-Value $oracle.compatible_v05 '#,0') 个组合符合限制，任意两色 OKLab 距离 ≤ $($newThreshold.max_pair_de)，组内 L 极差 ≤ $($newThreshold.max_L_span)，L 方差 ≤ $(Format-Value $newThreshold.max_L_variance '0.000000')。精确近邻按未量化混色与目标的色差确定，评分首位及配合混色记录候选计划，实际选用情况以实测表为准。</p>
<p>0.6 的空间项使用按原图局部对比度加权的重建误差，综合 1、4、10 格观看尺度。保留色准锚定、低频色差和载波检测，关闭直接的子像素与邻边惩罚。组内任意两色的亮度极差上限为 0.35，OKLab 距离上限为 0.45。</p>
<p>子像素按左上、右上、左下、右下排列。RGB 旁的数字是地图色码。实际组合展示众数 RGB 对应的一个排列，次数按混色 RGB 统计。平均组 ΔE 是把每组的混色与目标分别比较后取平均，均色 ΔE 则先在线性光下求整片均色再比较。</p>
<p>ΔL、Δa、Δb 和 ΔC 使用 OKLab 原始单位，均为结果减目标。Δh 取最短有符号角度差，任一色的色度低于 0.003 时显示“—”（null）。理论表使用单组混色，实际表使用整片均色。RGB 仅为显示时取整的值，误差使用未量化的均值。</p>
</footer>
<script>
const rows=Array.from(document.querySelectorAll('details')),toggle=document.getElementById('toggle');
const sync=()=>toggle.textContent=rows.every(r=>r.open)?'全部收起':'全部展开';
toggle.onclick=()=>{const on=!rows.every(r=>r.open);rows.forEach(r=>r.open=on);sync()};
rows.forEach(r=>r.addEventListener('toggle',sync));
</script>
</html>
"@
$report=Join-Path $Directory 'report.html'
[IO.File]::WriteAllText($report,$html,[Text.UTF8Encoding]::new($false))
Write-Output "$index targets · $report"
