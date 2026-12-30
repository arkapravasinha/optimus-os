# Runs the Windows installer with stand-ins for Docker and the network, and checks what it asks for.
$ErrorActionPreference = 'Stop'
$t = Join-Path ([IO.Path]::GetTempPath()) "optimus-$PID"; New-Item -ItemType Directory -Force $t | Out-Null
$env:LOCALAPPDATA = $t; $env:CI = ''; $env:OPTIMUS_NO_OPEN = '1'; $env:PORT = '6091'; $env:OPTIMUS_FILES = 'http://localhost:6091'
$global:calls = @()
function global:docker { $global:calls += "$args"; $global:LASTEXITCODE = 0 }
$global:compose = Join-Path (Get-Location).Path 'compose.yaml'
function global:Invoke-WebRequest { param($Uri, $OutFile, $TimeoutSec, [switch]$UseBasicParsing) if ($OutFile) { Copy-Item $global:compose $OutFile } }
$script = Get-Content -Raw install/install.ps1
$failed = 0
function Check($name, $good) { if ($good) { "PASS $name" } else { "FAIL $name   $($global:calls -join ' | ')"; $script:failed++ } }
Invoke-Expression $script
$f = Join-Path (Join-Path $t 'OptimusOS') 'compose.yaml'
Check 'the compose file is there' ((Test-Path $f) -and (Get-Content -Raw $f) -match 'optimus-os')
Check 'it downloads, then starts' (($global:calls -join '|') -match 'info\|compose -p optimus-os -f .* pull\|compose -p optimus-os -f .* up -d --no-build$')
$global:calls = @(); $env:OPTIMUS_COMMAND = 'stop'; Invoke-Expression $script
Check 'stop keeps the files' ($global:calls[-1] -match ' down$')
$global:calls = @(); $env:OPTIMUS_COMMAND = 'uninstall'; Invoke-Expression $script
Check 'uninstall keeps the files' ($global:calls[-1] -match ' down --rmi all$')
$global:calls = @(); $env:OPTIMUS_COMMAND = 'erase'; Invoke-Expression $script
Check 'erase removes everything' (($global:calls[-1] -match ' down -v --rmi all$') -and -not (Test-Path $f))
$global:calls = @(); $env:OPTIMUS_COMMAND = 'stop'; Invoke-Expression $script
Check 'stop without an installation does nothing' ($global:calls.Count -eq 1)
Remove-Item -Recurse -Force $t
if ($failed) { exit 1 }
