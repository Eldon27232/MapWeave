# Assemble a test shader around the actual filter in the target JAR.
param(
    [Parameter(Mandatory)][string]$TestResourceRoot,
    [string]$ModJar,
    [switch]$RenderPearl
)
$ErrorActionPreference='Stop'
$dst=Join-Path $TestResourceRoot 'assets/checks/shaders/core'
New-Item -ItemType Directory -Force -Path $dst|Out-Null
$vertex=Get-Content -Raw -LiteralPath "$PSScriptRoot/test.vsh"
$path='assets/mwview/shaders/core/wall.fsh'
if($ModJar) {
    $zip=[IO.Compression.ZipFile]::OpenRead((Resolve-Path -LiteralPath $ModJar).Path)
    try {
        $reader=[IO.StreamReader]::new($zip.GetEntry($path).Open())
        try { $shader=$reader.ReadToEnd() } finally { $reader.Dispose() }
    } finally { $zip.Dispose() }
} else {
    $shader=Get-Content -Raw -LiteralPath "$PSScriptRoot/../../../src/$path"
}
$begin=$shader.IndexOf('const int MAX_AF')
$end=$shader.IndexOf('void main()')
if($begin -lt 0 -or $end -lt $begin){ throw 'Cannot locate wall.frag filter' }
$filter=$shader.Substring($begin,$end-$begin).Replace(
    'texelFetch(Sampler0, at, level)', 'texelFetch(Sampler0, at, max(0,level-MW_FIRST))')
$out="#version 330"+[char]10+"uniform sampler2D Sampler0;"+[char]10+$filter+(Get-Content -Raw -LiteralPath "$PSScriptRoot/pattern.glsl")
if($RenderPearl) {
    $header="#version 330"+[char]10+"#extension GL_ARB_separate_shader_objects : require"
    $vertex=$vertex.Replace('#version 330',$header).Replace('gl_VertexID','gl_VertexIndex')
    $vertex=$vertex.Replace('flat out int testLevel;', 'layout(location=0) flat out int testLevel;')
    $out=$out.Replace('#version 330',$header).Replace('flat in int testLevel;', 'layout(location=0) flat in int testLevel;')
    $out=$out.Replace('out vec4 fragColor;', 'layout(location=0) out vec4 fragColor;')
}
Set-Content -LiteralPath "$dst/test.vsh" -Value $vertex -Encoding utf8NoBOM
Set-Content -LiteralPath "$dst/test.fsh" -Value $out -Encoding utf8NoBOM
