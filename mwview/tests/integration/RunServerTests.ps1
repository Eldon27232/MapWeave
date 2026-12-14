#requires -Version 7.0
# Dedicated Fabric GameTest; never use a live server directory.
param(
    [Parameter(Mandatory)][string]$ServerJar,
    [Parameter(Mandatory)][string]$LibraryClasspath,
    [Parameter(Mandatory)][string]$FabricLoader,
    [Parameter(Mandatory)][string]$FabricApi,
    [Parameter(Mandatory)][string]$GameTestApi,
    [Parameter(Mandatory)][string]$ModJar,
    [ValidateSet('basic','unmodded','connected','conflict')][string]$Test='basic',
    [string]$BuildRoot=(Join-Path $PSScriptRoot '../../build/gametest')
)
$ErrorActionPreference='Stop'
$java=(Get-Command java -CommandType Application | Select-Object -First 1).Source
$run=Join-Path ([IO.Path]::GetFullPath($BuildRoot,$PWD.Path)) ($Test+'-'+[guid]::NewGuid().ToString('N'))
$null=New-Item -ItemType Directory -Path "$run/classes","$run/mods","$run/reports","$run/home","$run/tmp"
Write-Output "GameTest: $run"
$server=(Resolve-Path -LiteralPath $ServerJar).Path
$loader=(Resolve-Path -LiteralPath $FabricLoader).Path
$api=(Resolve-Path -LiteralPath $GameTestApi).Path
$target=(Resolve-Path -LiteralPath $ModJar).Path
$sep=[IO.Path]::PathSeparator
$runtime=@($server,$loader,$LibraryClasspath) -join $sep
$cp=@($target,$api,$runtime) -join $sep
Copy-Item -LiteralPath $FabricApi,$api,$target -Destination "$run/mods"
$metadata=Get-Content -LiteralPath "$PSScriptRoot/connected/fabric.mod.json" -Raw|ConvertFrom-Json
switch($Test) {
    'basic' { $src='ServerTest.java'; $name='checks.ServerTest' }
    'unmodded' { $src='../net/NoClientTest.java'; $name='mwview.net.NoClientTest' }
    'connected' { $src='connected/WallCheck.java'; $name='checks.WallCheck' }
    'conflict' {
        $src='connected/conflict/ConflictCheck.java'
        $name='checks.ConflictCheck'
        $path="$PSScriptRoot/connected/conflict"
        $null=New-Item -ItemType Directory -Path "$run/third"
        Copy-Item -LiteralPath "$path/fabric.mod.json","$path/third.mixins.json" -Destination "$run/third"
        & javac -proc:none --release 25 -encoding UTF-8 -cp $cp -d "$run/third" "$path/SupportHook.java" "$path/Counts.java"
        if($LASTEXITCODE){throw 'Third-party fixture compilation failed'}
        & jar --create --file "$run/mods/hook.jar" -C "$run/third" .
        if($LASTEXITCODE){throw 'Third-party fixture packaging failed'}
        $cp="$run/mods/hook.jar$sep$cp"
    }
}
$metadata.entrypoints.'fabric-gametest'=@($name)
$metadata|ConvertTo-Json -Depth 6|Set-Content "$run/classes/fabric.mod.json" -Encoding utf8NoBOM
& javac -proc:none --release 25 -encoding UTF-8 -cp $cp -d "$run/classes" "$PSScriptRoot/$src"
if($LASTEXITCODE){throw 'GameTest compilation failed'}
& jar --create --file "$run/mods/check.jar" -C "$run/classes" .
if($LASTEXITCODE){throw 'GameTest packaging failed'}
@('server-ip=127.0.0.1','server-port=0','simulation-distance=4','view-distance=4') |
    Set-Content "$run/server.properties" -Encoding utf8NoBOM
$opts=@('-Duser.language=en','-XX:ActiveProcessorCount=4','-Xmx2304m',"-Djava.io.tmpdir=$run/tmp",
        "-Duser.home=$run/home",'-Dfabric.disableModShuffle=true','-Dfabric-api.gametest=true',
        '-Dhttps.proxyHost=127.0.0.1','-Dhttps.proxyPort=9','-Dhttp.proxyHost=127.0.0.1','-Dhttp.proxyPort=9',
        '-Dfabric-api.gametest.report-file=reports/server.xml','-cp',$runtime,'net.fabricmc.loader.impl.launch.knot.KnotServer','nogui')
$argsQuoted=($opts|ForEach-Object { '"'+$_+'"' }) -join ' '
$start=@{FilePath=$java;ArgumentList=$argsQuoted;WorkingDirectory=$run;PassThru=$true;
         RedirectStandardOutput="$run/game.log";RedirectStandardError="$run/game.err"}
if($IsWindows){$start.WindowStyle='Hidden'}
$job=Start-Process @start
if(!$job.WaitForExit(150000)){
    $job.Kill(); $job.WaitForExit()
    throw 'Isolated GameTest timed out'
}
Select-String 'VERIFY |required tests|Connected groups|optimizations|frame hooks|Caused by:|ERROR\]|AssertionError|retaining original' -Path "$run/game.log" |
    Select-Object -Last 24 | ForEach-Object Line
if($job.ExitCode -ne 0){Get-Content "$run/game.err" -Tail 8; throw "GameTest exit $($job.ExitCode)"}
[xml]$report=Get-Content -LiteralPath "$run/reports/server.xml" -Raw
$cases=$report.SelectNodes('//testcase[starts-with(@name, "mwviewcheck:")]')
$required=if($Test -eq 'connected'){2}else{1}
if($cases.Count -lt $required -or $report.SelectNodes('//failure | //error | //skipped').Count -ne 0){
    throw 'GameTest report incomplete or failed'
}
if($Test -eq 'conflict' -and !(Select-String 'tick=true support=false tracking=true sync=true' -Path "$run/game.log")){
    throw 'Unexpected conflict flags'
}
Write-Output "PASS $name ($($cases.Count) tests)"
