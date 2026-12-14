#requires -Version 7.0
# Creates the test mod, not a launcher. Keep this JAR out of normal game profiles.
param(
    [Parameter(Mandatory)][string]$GameJar,
    [Parameter(Mandatory)][string]$LibraryClasspath,
    [Parameter(Mandatory)][string]$FabricLoader,
    [Parameter(Mandatory)][string]$FabricApi,
    [Parameter(Mandatory)][string]$ClientGameTestApi,
    [Parameter(Mandatory)][string]$ModJar,
    [ValidateSet('frames','single','large','disconnect','gpu')][string]$Test='frames',
    [string]$BuildRoot=(Join-Path $PSScriptRoot '../../build/client-tests')
)
$ErrorActionPreference='Stop'
$run=Join-Path ([IO.Path]::GetFullPath($BuildRoot,$PWD.Path)) ($Test+'-'+[guid]::NewGuid().ToString('N'))
$classes=Join-Path $run 'classes'
$null=New-Item -ItemType Directory -Path $classes,"$run/deps"
$target=(Resolve-Path -LiteralPath $ModJar).Path
$loader=(Resolve-Path -LiteralPath $FabricLoader).Path
$api=(Resolve-Path -LiteralPath $FabricApi).Path
$game=(Resolve-Path -LiteralPath $GameJar).Path
$testApi=(Resolve-Path -LiteralPath $ClientGameTestApi).Path
foreach($path in $loader,$api) {
    $zip=[IO.Compression.ZipFile]::OpenRead($path)
    try {
        foreach($item in $zip.Entries) {
            if($item.FullName -like 'META-INF/jars/*.jar'){
                [IO.Compression.ZipFileExtensions]::ExtractToFile($item,"$run/deps/$($item.Name)",$true)
            }
        }
    } finally { $zip.Dispose() }
}
$cp=@($target,$testApi,$game,$loader,"$run/deps/*",$LibraryClasspath) -join [IO.Path]::PathSeparator
$meta=@{schemaVersion=1; id='mwviewcheck'; version='1.0.0'; environment='client'}
if($Test -eq 'gpu') {
    $gpu="$PSScriptRoot/../sampling/gpu"
    $zip=[IO.Compression.ZipFile]::OpenRead($target)
    try {
        $reader=[IO.StreamReader]::new($zip.GetEntry('fabric.mod.json').Open())
        try { $version=($reader.ReadToEnd() | ConvertFrom-Json).depends.minecraft }
        finally { $reader.Dispose() }
    } finally { $zip.Dispose() }
    if($version -notin '26.1.2','26.3'){throw 'Unsupported MWView GPU test version'}
    $src=@("$gpu/FootprintTest.java","$gpu/AtlasReadback.java","$gpu/ColourReadback.java","$gpu/$version/ProbeDevice.java")
    if($version -eq '26.1.2'){ $src+="$gpu/MipTimings.java" }
    & "$gpu/PrepareProbe.ps1" -TestResourceRoot $classes -ModJar $target -RenderPearl:($version -eq '26.3')
    $entry='checks.FootprintTest'
} else {
    $src=@("$PSScriptRoot/FrameTest.java","$PSScriptRoot/FrameProbe.java")
    $mixins=@('FrameProbe','WallProbe')
    $entry='checks.FrameTest'
    if($Test -eq 'single') {
        $src+="$PSScriptRoot/NoPeer.java"
        $mixins+='NoPeer'
    }
    if($Test -in 'large','disconnect') {
        $src+="$PSScriptRoot/LargeWall.java"
        $entry='checks.LargeWall'
    }
    if($Test -eq 'disconnect') {
        $src+="$PSScriptRoot/DisconnectTest.java"
        $entry='checks.DisconnectTest'
    }
    @{required=$true;package='checks.mixin';compatibilityLevel='JAVA_25';client=$mixins;injectors=@{defaultRequire=1}} |
        ConvertTo-Json -Depth 5 | Set-Content "$classes/checks.mixins.json" -Encoding utf8NoBOM
    $meta.mixins=@('checks.mixins.json')
}
$meta.entrypoints=@{'fabric-client-gametest'=@($entry)}
if($Test -eq 'gpu' -and $version -eq '26.3'){ $meta.entrypoints.client=@('checks.ProbeDevice') }
$meta|ConvertTo-Json -Depth 5|Set-Content "$classes/fabric.mod.json" -Encoding utf8NoBOM
& javac -proc:none --release 25 -encoding UTF-8 -cp $cp -d $classes @src
if($LASTEXITCODE){throw 'Client GameTest compilation failed'}
$jar="$run/mwviewcheck-$Test.jar"
& jar --create --file $jar -C $classes .
if($LASTEXITCODE){throw 'Client GameTest packaging failed'}
Write-Output $jar
