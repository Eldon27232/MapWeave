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
    & cargo test @common --example gamut
    if($LASTEXITCODE){throw 'Colour enumeration checks failed.'}
    & cargo test @common --example continuous
    if($LASTEXITCODE){throw 'Palette-limit checks failed.'}
    & "$tree/desktop/tests/run.ps1" -Compiler $Compiler
    if($LASTEXITCODE){throw 'Portable project tests failed.'}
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
    & "$tree/mapweave.exe" "$tree/ui/demo/original.png" --frame 65x67 --crop 8.5,4,248,242 --filter lanczos3 --exposure -0.1 --mode 1:9 --quality ultra --backend cpu --height 32 --distances none --out "$work/nine"
    if($LASTEXITCODE){throw 'Nine-cell smoke test failed.'}
    $nine=Get-Content -Raw -LiteralPath "$work/nine/report.json"|ConvertFrom-Json
    if($nine.template.spec -ne 'MW9' -or ($nine.map_pixels -join 'x') -ne '195x201' -or
        $nine.replayed_pixels -ne (195*201) -or $nine.tone_mismatches -ne 0 -or
        $nine.shadow_detail.enabled -or $nine.shadow_detail.changed_pixels -ne 0 -or
        ($nine.color_error.views.block -join ',') -ne '2,4,8,16' -or
        $nine.color_error.p95 -lt $nine.color_error.p50 -or !(Test-Path -LiteralPath "$work/nine/error.png")){
        throw 'Invalid nine-cell projection or colour diagnostics.'
    }
    & "$tree/mapweave.exe" "$tree/ui/demo/original.png" --mode 1:1 --backend cpu --height 32 --distances none --shadow-detail --out "$work/shadow"
    if($LASTEXITCODE){throw 'Shadow-detail smoke test failed.'}
    $shadow=Get-Content -Raw -LiteralPath "$work/shadow/report.json"|ConvertFrom-Json
    if(!$shadow.shadow_detail.enabled -or !$shadow.settings.shadow_detail -or
        $shadow.shadow_detail.changed_pixels -le 0 -or $shadow.tone_mismatches -ne 0 -or
        (Get-FileHash -LiteralPath "$work/shadow/original.png").Hash -ne (Get-FileHash -LiteralPath "$tree/ui/demo/original.png").Hash){
        throw 'The shadow-detail guide must not change the calibrated reference.'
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
