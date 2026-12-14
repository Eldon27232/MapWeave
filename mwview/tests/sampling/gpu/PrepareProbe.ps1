# Build resources in a separate Fabric Client GameTest mod with entry point checks.FootprintTest.
param([Parameter(Mandatory)][string]$TestResourceRoot)
$ErrorActionPreference='Stop'
$dst=Join-Path $TestResourceRoot 'assets/checks/shaders/core'
New-Item -ItemType Directory -Force -Path $dst|Out-Null
Copy-Item -LiteralPath "$PSScriptRoot/test.vsh" -Destination $dst
$shader=Get-Content -Raw -LiteralPath "$PSScriptRoot/../../../src/assets/mwview/shaders/core/wall.fsh"
$begin=$shader.IndexOf('const int MAX_AF')
$end=$shader.IndexOf('void main()')
if($begin -lt 0 -or $end -lt $begin){ throw 'Cannot locate wall.frag filter' }
$filter=$shader.Substring($begin,$end-$begin).Replace(
    'texelFetch(Sampler0, at, level)', 'texelFetch(Sampler0, at, max(0,level-MW_FIRST))')
$out="#version 330"+[char]10+"uniform sampler2D Sampler0;"+[char]10+$filter+(Get-Content -Raw -LiteralPath "$PSScriptRoot/pattern.glsl")
Set-Content -LiteralPath "$dst/test.fsh" -Value $out -Encoding utf8
