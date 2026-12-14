#requires -Version 7.3
# PowerShell 7. Candidate may be an anchored file or a directory of material-separated slices.
# Each directory is checked independently, using all immediate *.litematic files.
# pwsh -File verify-sparse.ps1 -Original old.litematic -Candidate path/to/slices
param(
    [Parameter(Mandatory)][string]$Original, [string[]]$Candidate,
    [string]$Minecraft = (Join-Path $env:APPDATA '.minecraft'),
    [string]$JavaHome = $env:JAVA_HOME
)
$ErrorActionPreference = 'Stop'
$targets = @((Resolve-Path -LiteralPath $Original).Path)
foreach ($path in $Candidate) { $targets += (Resolve-Path -LiteralPath $path).Path }
$version = Join-Path $Minecraft 'versions/26.1.2/26.1.2'
$jar = "$version.jar"
if ((Get-FileHash -Algorithm SHA1 -LiteralPath $jar).Hash -ne '4e618f09a0c649dde3fdf829df443ce0b8831e65') {
    throw 'Expected the official Java Edition 26.1.2 client JAR.'
}
if (-not $JavaHome) { $JavaHome = Split-Path (Split-Path (Get-Command javac -CommandType Application | Select-Object -First 1).Source) }
$versionData = Get-Content -Raw -LiteralPath "$version.json" | ConvertFrom-Json
$libs = $versionData.libraries | ForEach-Object {
    if ($_.downloads.artifact.path) {
        $path = Join-Path $Minecraft "libraries/$($_.downloads.artifact.path)"
        if (Test-Path -LiteralPath $path) { (Resolve-Path -LiteralPath $path).Path }
    }
}
$cp = (@('.', (Resolve-Path -LiteralPath $jar).Path) + $libs) -join [IO.Path]::PathSeparator
$work = [IO.Directory]::CreateTempSubdirectory('MapWeave-sparse-').FullName
Push-Location -LiteralPath $work
try {
    & "$JavaHome/bin/javac.exe" -encoding UTF-8 -proc:none -cp $cp -d . "$PSScriptRoot/VerifySparse.java"
    if ($LASTEXITCODE -ne 0) { throw 'Compilation failed.' }
    & "$JavaHome/bin/java.exe" '-Xmx1536m' '-Djava.awt.headless=true' -cp $cp VerifySparse @targets
    if ($LASTEXITCODE -ne 0) { throw 'Validation failed.' }
} finally {
    Pop-Location
    # Only the unique folder created above contains compiled classes/game logs.
    $parent = [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetFullPath([IO.Path]::GetTempPath()))
    if ((Split-Path $work -Parent) -eq $parent -and (Split-Path $work -Leaf) -like 'MapWeave-sparse-*') {
        Remove-Item -LiteralPath $work -Recurse -Force
    }
}
