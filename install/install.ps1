# Installs Optimus OS on Windows 10 or 11, in a window of the web browser. In PowerShell:
#   irm https://raw.githubusercontent.com/arkapravasinha/optimus-os/main/install/install.ps1 | iex
# To stop, update or uninstall, set the command first:
#   $env:OPTIMUS_COMMAND = 'stop'      (or 'update', 'uninstall', 'erase')
& {
    $ErrorActionPreference = 'Stop'
    $files = if ($env:OPTIMUS_FILES) { $env:OPTIMUS_FILES } else { 'https://github.com/arkapravasinha/optimus-os/releases/latest/download' }
    $base = if ($env:LOCALAPPDATA) { $env:LOCALAPPDATA } else { $HOME }
    $dir = Join-Path $base 'OptimusOS'
    $file = Join-Path $dir 'compose.yaml'
    if (-not $env:PORT) { $env:PORT = '6080' }
    $page = "http://localhost:$($env:PORT)"
    $command = if ($env:OPTIMUS_COMMAND) { $env:OPTIMUS_COMMAND } else { 'start' }
    $env:OPTIMUS_COMMAND = $null

    # Docker writes its progress to the error stream, which must not stop the script.
    function Invoke-Docker { $ErrorActionPreference = 'Continue'; & docker @args; if ($LASTEXITCODE -ne 0) { throw "docker $($args -join ' ') failed." } }
    function Test-Docker { $ErrorActionPreference = 'Continue'; & docker @args *> $null; $LASTEXITCODE -eq 0 }
    function Invoke-Compose { Invoke-Docker compose -p optimus-os -f $file @args }

    try {
        if (-not (Get-Command docker -ErrorAction SilentlyContinue)) {
            throw 'Docker is missing. Install Docker Desktop from https://www.docker.com/products/docker-desktop/ (or run: winget install Docker.DockerDesktop), start it, then run this again.'
        }
        if (-not (Test-Docker info)) { throw 'Docker is not running. Start Docker Desktop, wait until it is ready, then run this again.' }
        if ($command -notin 'start', 'update' -and -not (Test-Path $file)) { throw "Nothing is installed in $dir." }

        switch ($command) {
            { $_ -in 'start', 'update' } {
                New-Item -ItemType Directory -Force $dir | Out-Null
                [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
                Invoke-WebRequest -UseBasicParsing "$files/compose.yaml" -OutFile "$file.new"
                Move-Item -Force "$file.new" $file
                Write-Host 'Downloading Optimus OS (about 700 MB the first time)'
                Invoke-Compose pull
                Invoke-Compose up -d --no-build
                $ready = $false
                foreach ($i in 1..60) {
                    try { Invoke-WebRequest -UseBasicParsing $page -TimeoutSec 5 | Out-Null; $ready = $true; break } catch { Start-Sleep 1 }
                }
                if (-not $ready) { throw "It did not answer within a minute. If port $($env:PORT) is in use, choose another one: `$env:PORT = '6090'" }
                Write-Host "Optimus OS is running: $page (only this computer can reach it)"
                if (-not $env:OPTIMUS_NO_OPEN) { Start-Process $page }
            }
            'stop' { Invoke-Compose down; Write-Host 'Stopped. Your settings and files are kept.' }
            'uninstall' { Invoke-Compose down --rmi all; Write-Host "Removed. Your settings and files are kept in a Docker volume. To erase them too, use the command 'erase'." }
            'erase' { Invoke-Compose down -v --rmi all; Remove-Item -Recurse -Force $dir; Write-Host 'Removed, together with everything kept inside.' }
            default { throw "Unknown command '$command'. Use start, stop, update, uninstall or erase." }
        }
    }
    catch { Write-Host "Optimus OS: $($_.Exception.Message)" -ForegroundColor Red; if ($env:CI) { exit 1 } }
}
