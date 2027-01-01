# Installs the built Sonora for this user, drives the installed app, then removes it again.
# Stops before doing anything if Sonora is already installed.
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
$home_ = Join-Path $env:LOCALAPPDATA 'Sonora'
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Sonora'
if ((Test-Path $home_) -or (Test-Path $key)) { Write-Host 'RESULT: stopped, Sonora is already installed'; exit 2 }
$setup = Get-ChildItem 'target\release\bundle\nsis\*-setup.exe' | Sort-Object LastWriteTime | Select-Object -Last 1
$bad = 0
function Assert-That($what, $ok) { if ($ok) { Write-Host "ok    $what" } else { Write-Host "FAIL  $what"; $script:bad++ } }

$p = Start-Process $setup.FullName '/S' -Wait -PassThru
Assert-That "installer exit code $($p.ExitCode)" ($p.ExitCode -eq 0)
$exe = Join-Path $home_ 'sonora.exe'
Assert-That 'program installed' (Test-Path $exe)
Assert-That 'licence notices installed' (Test-Path (Join-Path $home_ 'THIRD-PARTY-NOTICES.txt'))
Assert-That 'listed in Windows installed apps' (Test-Path $key)
$menu = Get-ChildItem (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs') -Recurse -Filter 'Sonora.lnk'
Assert-That 'in the Start menu' ([bool]$menu)
if (Test-Path $exe) {
  $env:SONORA_EXE = $exe
  & pnpm exec playwright test listening
  Assert-That 'installed app passes the listening test' ($LASTEXITCODE -eq 0)
}
$un = Join-Path $home_ 'uninstall.exe'
if (Test-Path $un) {
  Start-Process $un '/S' -Wait
  foreach ($i in 1..40) { if (-not (Test-Path $exe)) { break }; Start-Sleep -Milliseconds 250 }
}
Assert-That 'program removed' (-not (Test-Path $exe))
Assert-That 'no longer in Windows installed apps' (-not (Test-Path $key))
Write-Host "RESULT: $bad failed"
exit $bad
