#requires -Version 7.3
param([string]$Compiler)
$ErrorActionPreference='Stop'
if (!$Compiler) {
    $vswhere = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio\Installer\vswhere.exe'
    $Compiler = & $vswhere -latest -find 'MSBuild\Current\Bin\Roslyn\csc.exe' | Select-Object -First 1
}
$dir=[IO.Directory]::CreateTempSubdirectory('MW-ProjectTests-').FullName
try {
    & $Compiler /nologo /utf8output /codepage:65001 /langversion:latest /target:exe /platform:x64 /r:System.Web.Extensions.dll /out:"$dir/check.exe" "$PSScriptRoot/../Project.cs" "$PSScriptRoot/ProjectChecks.cs"
    if($LASTEXITCODE){throw 'Project tests did not compile'}
    & "$dir/check.exe" $dir
    if($LASTEXITCODE){throw 'Project tests failed'}
} finally {
    $tmp=[IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetFullPath([IO.Path]::GetTempPath()))
    if((Split-Path -Parent $dir) -eq $tmp -and (Split-Path -Leaf $dir) -like 'MW-ProjectTests-*'){
        Remove-Item -LiteralPath $dir -Recurse -Force
    }
}
