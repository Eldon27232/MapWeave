@echo off
setlocal
set "MW_HOME=%~dp0"
set "MW_IMAGE=%~1"
powershell.exe -NoProfile -STA -Command "$ErrorActionPreference='Stop'; $path=$env:MW_IMAGE; if(!$path){ Add-Type -AssemblyName System.Windows.Forms; $dlg=New-Object System.Windows.Forms.OpenFileDialog; $dlg.Title='MapWeave'; $dlg.Filter='Image|*.png;*.jpg;*.jpeg;*.bmp;*.webp'; if($dlg.ShowDialog() -ne 'OK'){exit 0}; $path=$dlg.FileName }; & (Join-Path $env:MW_HOME 'mapweave.exe') $path --config (Join-Path $env:MW_HOME 'settings.json'); exit $LASTEXITCODE"
pause
