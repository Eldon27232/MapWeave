#requires -Version 7.0
# JDK 25. All input dependencies are read locally.
param(
    [Parameter(Mandatory)][string]$GameJar,
    [Parameter(Mandatory)][string]$LibraryClasspath,
    [Parameter(Mandatory)][string]$FabricLoader,
    [Parameter(Mandatory)][string]$FabricApi,
    [string]$MapWeaveRoot,
    [string]$ReferenceDirectory,
    [switch]$RunTests,
    [switch]$Wall,
    [switch]$Benchmark,
    [string]$BuildRoot = (Join-Path $PSScriptRoot 'build'),
    [ValidateSet('26.1.2','26.3')][string]$MinecraftVersion = '26.1.2'
)
$ErrorActionPreference = 'Stop'
$game = (Resolve-Path -LiteralPath $GameJar).Path
$loader = (Resolve-Path -LiteralPath $FabricLoader).Path
$api = (Resolve-Path -LiteralPath $FabricApi).Path
if ($ReferenceDirectory -and !$MapWeaveRoot) { $MapWeaveRoot = "$PSScriptRoot/../mapweave" }
if ($MapWeaveRoot) { $MapWeaveRoot = (Resolve-Path -LiteralPath $MapWeaveRoot).Path }
if ($ReferenceDirectory) { $ReferenceDirectory = (Resolve-Path -LiteralPath $ReferenceDirectory).Path }
$BuildRoot = [IO.Path]::GetFullPath($BuildRoot,$PWD.Path)
$javac = (Get-Command javac -CommandType Application | Select-Object -First 1).Source
$java  = (Get-Command java -CommandType Application | Select-Object -First 1).Source
$jar   = (Get-Command jar -CommandType Application | Select-Object -First 1).Source
$sep = [IO.Path]::PathSeparator
Push-Location -LiteralPath $PSScriptRoot
try {
    $build = Join-Path $BuildRoot ([Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path "$build/deps","$build/classes" | Out-Null
    foreach ($dependency in $api,$loader) {
        $z = [IO.Compression.ZipFile]::OpenRead($dependency)
        try {
            foreach ($entry in $z.Entries) {
                if ($entry.FullName -notlike 'META-INF/jars/*.jar') { continue }
                [IO.Compression.ZipFileExtensions]::ExtractToFile($entry,"$build/deps/$($entry.Name)",$true)
            }
        } finally { $z.Dispose() }
    }
    $cp = @($game, $loader, "$build/deps/*", $LibraryClasspath) -join $sep
    $stage = "$build/src"
    Copy-Item -LiteralPath src -Destination $stage -Recurse
    foreach ($package in 'mwview','moyufu') {
        Get-ChildItem -LiteralPath "ports/$MinecraftVersion/$package" | Copy-Item -Destination "$stage/$package" -Force -Recurse
    }
    $extra = @()
    if ($MinecraftVersion -eq '26.1.2') {
        $metadata = Get-Content -LiteralPath "$stage/fabric.mod.json" -Raw | ConvertFrom-Json
        $metadata.entrypoints.main += 'mwview.server.WallControl'
        $metadata.mixins += 'mwview.server.mixins.json'
        $metadata | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath "$stage/fabric.mod.json" -Encoding utf8NoBOM
        $extra = @('-C', "ports/$MinecraftVersion", 'mwview.server.mixins.json')
    } else {
        $metadata = Get-Content -LiteralPath "$stage/fabric.mod.json" -Raw | ConvertFrom-Json
        $metadata.depends.minecraft = $MinecraftVersion
        $metadata.version = $metadata.version.Replace('mc26.1.2',"mc$MinecraftVersion")
        $metadata | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath "$stage/fabric.mod.json" -Encoding utf8NoBOM
        $mixins = Get-Content -LiteralPath "$stage/mwview.client.mixins.json" -Raw | ConvertFrom-Json
        $mixins.client += 'PipelineAccess'
        $mixins | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath "$stage/mwview.client.mixins.json" -Encoding utf8NoBOM
        $shader = "$stage/assets/mwview/shaders/core/wall.fsh"
        $source = Get-Content -LiteralPath $shader -Raw
        $header = Get-Content -LiteralPath "ports/$MinecraftVersion/wall-header.glsl" -Raw
        Copy-Item -LiteralPath "ports/$MinecraftVersion/wall.vsh" -Destination "$stage/assets/mwview/shaders/core/wall.vsh" -Force
        [IO.File]::WriteAllText($shader, $header + [char]10 + $source.Substring($source.IndexOf('const int MAX_AF')))
        foreach ($ext in 'vsh','fsh') {
            $file = "$stage/assets/mwview/shaders/core/mip_build.$ext"
            $glsl = (Get-Content -LiteralPath $file -Raw).Replace('#version 330', "#version 330`n#extension GL_ARB_separate_shader_objects : require")
            $glsl = $glsl.Replace('gl_VertexID','gl_VertexIndex')
            $glsl = $glsl -replace '(?m)^flat (in|out) ivec4 region;', 'layout(location = 0) flat $1 ivec4 region;'
            $glsl = $glsl -replace '(?m)^flat (in|out) ivec4 config;', 'layout(location = 1) flat $1 ivec4 config;'
            $glsl = $glsl.Replace('out vec4 fragColor;', 'layout(location = 0) out vec4 fragColor;')
            [IO.File]::WriteAllText($file,$glsl)
        }
    }
    $sources = (Get-ChildItem -LiteralPath $stage -Filter '*.java' -Recurse -File).FullName
    & $javac -proc:none --release 25 -encoding UTF-8 -cp $cp -d "$build/classes" @sources
    if ($LASTEXITCODE) { throw "javac failed: $LASTEXITCODE" }
    $version = (Get-Content -LiteralPath "$stage/fabric.mod.json" -Raw | ConvertFrom-Json).version
    $out = Join-Path $BuildRoot "MWView-$version.jar"
    & $jar --create --date=2026-01-01T00:00:00Z --file $out -C "$build/classes" . -C $stage fabric.mod.json -C $stage mwview.client.mixins.json -C $stage mwview.network.mixins.json -C $stage wallmaps.mixins.json -C $stage assets -C . LICENSE -C $stage LICENSE-MapMipMapMod -C $stage NOTICE-MapMipMapMod.txt @extra
    if ($LASTEXITCODE) { throw "jar failed: $LASTEXITCODE" }
    Write-Output $out
    if ($RunTests -or $MapWeaveRoot -or $Wall -or $Benchmark) {
        $cp = "$out$sep$cp"
        $checks = @('tests/sampling/SamplingTest.java', 'tests/net/ProtocolCheck.java', 'tests/moyufu/wallmaps/GridTest.java',
                    'tests/client/AtlasLayoutTest.java', 'tests/geometry/GeometryProbe.java', 'tests/sampling/ProofTest.java')
        if ($Benchmark) { $checks += 'tests/sampling/BatchBench.java' }
        & $javac -proc:none --release 25 -encoding UTF-8 -cp $cp -d "$build/tests" @checks
        if ($LASTEXITCODE) { throw 'Test compilation failed' }
        $cp = "$build/tests$sep$cp"
        Push-Location $build
        try {
            $samples = @()
            if ($MapWeaveRoot) { $samples += $MapWeaveRoot }
            if ($ReferenceDirectory) { $samples += $ReferenceDirectory }
            if ($Wall) { $samples += 'wall' }
            & $java -cp $cp mwview.sampling.SamplingTest @samples
            if ($LASTEXITCODE) { throw 'Sampling check failed' }
            if ($MapWeaveRoot) { & $java -cp $cp mwview.sampling.ProofTest $MapWeaveRoot }
            else { & $java -cp $cp mwview.sampling.ProofTest }
            if ($LASTEXITCODE) { throw 'Template and colour probe check failed' }
            & $java -cp $cp mwview.net.ProtocolCheck $build
            if ($LASTEXITCODE) { throw 'Protocol check failed' }
            & $java -cp $cp moyufu.wallmaps.GridTest
            if ($LASTEXITCODE) { throw 'Wall grid check failed' }
            & $java -cp $cp mwview.client.AtlasLayoutTest
            if ($LASTEXITCODE) { throw 'Atlas layout check failed' }
            & $java -cp $cp moyufu.wallmaps.GeometryProbe
            if ($LASTEXITCODE) { throw 'Geometry check failed' }
            if ($Benchmark) {
                & $java '-XX:ActiveProcessorCount=4' '-Xms512m' '-Xmx512m' -cp $cp mwview.sampling.BatchBench
                if ($LASTEXITCODE) { throw 'Sampling benchmark failed' }
            }
        } finally { Pop-Location }
    }
} finally { Pop-Location }
