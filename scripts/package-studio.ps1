#requires -Version 7.3
# Package committed MapWeave sources, not the working directory or local art.
param(
    [string]$Destination = (Join-Path $PSScriptRoot '../dist'),
    [string]$Cache = (Join-Path ([IO.Path]::GetTempPath()) 'MapWeave-compiler-cache'),
    [string]$Compiler,
    [switch]$Offline
)
$ErrorActionPreference='Stop'
if(!$IsWindows -or ![Environment]::Is64BitOperatingSystem){throw 'This package targets Windows x64.'}
$repo=Split-Path -Parent $PSScriptRoot
git -C $repo diff --quiet HEAD -- mapweave
if($LASTEXITCODE){throw 'Commit the MapWeave changes first. Only the current commit is packaged.'}
$commit=git -C $repo rev-parse HEAD
if($LASTEXITCODE){throw 'Use a Git checkout to prepare a source-inclusive release.'}
$version=([regex]::Match([IO.File]::ReadAllText("$repo/mapweave/Cargo.toml"),'(?m)^version\s*=\s*"([0-9.]+)"')).Groups[1].Value
if(!$version){throw 'No package version.'}
$release="MapWeave-Studio-$version-win-x64"
$dir=[IO.Path]::GetFullPath($Destination)
[IO.Directory]::CreateDirectory($dir)|Out-Null
$zip=Join-Path $dir "$release.zip"
if(Test-Path -LiteralPath $zip){throw "Already exists: $zip"}
$work=[IO.Directory]::CreateTempSubdirectory('MapWeave-package-').FullName
$tree=Join-Path $work $release
$source=Join-Path $work 'source.zip'
$archive=Join-Path $work 'release.zip'
$flags=$env:CARGO_ENCODED_RUSTFLAGS
$target=$env:CARGO_TARGET_DIR
try {
    git -C $repo archive --format=zip "--output=$source" "HEAD:mapweave"
    if($LASTEXITCODE){throw 'Cannot export source tree.'}
    [IO.Compression.ZipFile]::ExtractToDirectory($source,$tree)
    $cargoHome=if($env:CARGO_HOME){[IO.Path]::GetFullPath($env:CARGO_HOME)}else{Join-Path $HOME '.cargo'}
    # rustc applies the last matching rule. Remap the more specific paths last
    # so a Cargo cache under the profile never exposes its local parent folders.
    $argsRust=@("--remap-path-prefix=$HOME=/home/builder","--remap-path-prefix=$work=/build",
                "--remap-path-prefix=$cargoHome=/cargo","--remap-path-prefix=$tree=/src")
    $hostLine=(rustc -vV | Where-Object { $_ -like 'host:*' })
    if($hostLine -notmatch 'host: x86_64-pc-windows-(gnu|msvc)$'){throw 'Use an x86_64 Windows Rust toolchain.'}
    # The self-contained GNU toolchain has no external assembler for raw-dylib.
    if($hostLine -match '-gnu$'){$argsRust+=@('--cfg','getrandom_backend="windows_legacy"')}
    $env:CARGO_ENCODED_RUSTFLAGS=$argsRust -join [char]31
    $env:CARGO_TARGET_DIR=Join-Path $work 'target'
    $common=@('--release','--locked','--manifest-path',"$tree/Cargo.toml")
    if($Offline){$common+='--offline'}
    & cargo build @common
    if($LASTEXITCODE){throw 'Engine build failed.'}
    & cargo test @common
    if($LASTEXITCODE){throw 'Engine checks failed.'}
    $measure=@('--release','--locked','--manifest-path',"$tree/verify/metrics/Cargo.toml")
    if($Offline){$measure+='--offline'}
    & cargo test @measure
    if($LASTEXITCODE){throw 'Map diagnostics checks failed.'}
    Copy-Item -LiteralPath "$env:CARGO_TARGET_DIR/release/mapweave.exe" -Destination $tree
    & "$tree/desktop/build.ps1" -Cache $Cache -Compiler $Compiler -Offline:$Offline
    if($LASTEXITCODE){throw 'Desktop build failed.'}
    foreach($file in 'mapweave.exe','MapWeave-Studio.exe'){
        $bytes=[IO.File]::ReadAllBytes("$tree/$file")
        foreach($encoding in [Text.Encoding]::UTF8,[Text.Encoding]::Unicode){
            $strings=$encoding.GetString($bytes)
            if($strings -match '(?i)[a-z]:[/\\]users[/\\]|/home/builder[/\\]|MapWeave-package-'){
                throw "Unexpected local build path in $file"
            }
        }
    }
    & "$tree/mapweave.exe" --demo --size 65x67 --mode both --backend cpu --split --out "$work/replay"
    if($LASTEXITCODE){throw 'Packaged CLI smoke test failed.'}
    foreach($mode in '1x1','1x4'){
        $report=Get-Content -Raw -LiteralPath "$work/replay/$mode/report.json"|ConvertFrom-Json
        if($report.generator_version -ne $version -or $report.tone_mismatches -ne 0){throw 'Wrong CLI version or replay mismatch.'}
        foreach($f in 'full.litematic','full.mwtemplate','tiles.csv','materials.csv','supplies.csv','slices.csv'){
            if(!(Test-Path -LiteralPath "$work/replay/$mode/$f" -PathType Leaf)){throw "Missing $f"}
        }
    }
    Set-Content -Encoding utf8NoBOM -LiteralPath "$tree/BUILD.txt" -Value @("MapWeave Studio $version","Commit: $commit","$hostLine",(rustc --version))
    [IO.Compression.ZipFile]::CreateFromDirectory($tree,$archive,[IO.Compression.CompressionLevel]::Optimal,$true)
    [IO.File]::Copy($archive,$zip,$false)
    Get-FileHash -LiteralPath $zip -Algorithm SHA256
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS=$flags
    $env:CARGO_TARGET_DIR=$target
    $parent=[IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetFullPath([IO.Path]::GetTempPath()))
    if((Split-Path $work -Parent) -eq $parent -and (Split-Path $work -Leaf) -like 'MapWeave-package-*'){
        Remove-Item -LiteralPath $work -Recurse -Force
    }
}
