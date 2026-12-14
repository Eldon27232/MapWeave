# Run with PowerShell 7 and Visual Studio 2022's Roslyn compiler.
param(
    [string]$Compiler,
    [switch]$Offline,
    [string]$Cache = (Join-Path ([IO.Path]::GetTempPath()) 'MapWeave-compiler-cache')
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
if (!$Compiler) {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    $Compiler = & $vswhere -latest -find 'MSBuild\Current\Bin\Roslyn\csc.exe' | Select-Object -First 1
}
if (!$Compiler -or !(Test-Path $Compiler)) { throw 'Missing Roslyn compiler. Specify -Compiler <csc.exe>.' }

$version = '1.0.4370.26'
$package = 'microsoft.web.webview2'
$staging = Join-Path $Cache "$package.$version"
$archive = "$staging.nupkg"
[IO.Directory]::CreateDirectory($Cache) | Out-Null
if (!(Test-Path -LiteralPath $archive)) {
    if ($Offline) { throw "Offline build needs the cached WebView2 SDK: $archive" }
    Invoke-WebRequest "https://api.nuget.org/v3-flatcontainer/$package/$version/$package.$version.nupkg" -OutFile $archive
}
if ((Get-FileHash -LiteralPath $archive).Hash -ne '1C0DACAC84B70109B3FD42F90C53A0BA942ABC3A87590D7A4E0CCD86E4A06CF4') {
    throw "Unexpected WebView2 SDK checksum: $archive"
}
[IO.Compression.ZipFile]::ExtractToDirectory($archive, $staging, $true)
foreach ($name in 'LICENSE','NOTICE') {
    Copy-Item -LiteralPath "$staging/$name.txt" -Destination "$PSScriptRoot/WebView2-$name.txt" -Force
}
Copy-Item -LiteralPath "$staging/runtimes/win-x64/native/WebView2Loader.dll" -Destination $root -Force
$refs = @('System.Windows.Forms','System.Drawing','System.Web.Extensions') | ForEach-Object { "/r:$_.dll" }
foreach ($part in 'Core', 'WinForms') {
    $file = "Microsoft.Web.WebView2.$part.dll"
    Copy-Item -LiteralPath "$staging/lib/net462/$file" -Destination $root -Force
    $refs += "/r:$root/$file"
}
if (Test-Path "$PSScriptRoot/MapWeave.ico") { $refs += "/win32icon:$PSScriptRoot/MapWeave.ico" }
& $Compiler /nologo /utf8output /codepage:65001 /langversion:latest /optimize+ /target:winexe /platform:x64 /out:"$root/MapWeave-Studio.exe" @refs "$PSScriptRoot/Studio.cs" "$PSScriptRoot/Project.cs"
if ($LASTEXITCODE -ne 0) { throw 'MapWeave Studio compilation failed' }
