[CmdletBinding(SupportsShouldProcess, ConfirmImpact = 'High')]
param(
    [Parameter(Mandatory, Position = 0)]
    [ValidateSet('start', 'stop', 'env', 'status', 'rebuild', 'reset')]
    [string] $Command,

    [ValidateSet('servers', 'nextcloud', 'nextcloud-apache', 'nextcloud-nginx', 's3', 'desktop', 'packages', 'all')]
    [string] $Profile = 'servers'
)

# Settings

$project = 'hoplix-test'
$composeFile = Join-Path $PSScriptRoot '..\tests\servers\compose.yaml'
$env:HOPLIX_TEST_HOME = $env:USERPROFILE -replace '\\', '/'

$profiles = [ordered]@{
    'servers'          = @('servers')
    'nextcloud-apache' = @('nextcloud-apache')
    'nextcloud-nginx'  = @('nextcloud-fpm', 'nextcloud-nginx')
    's3'               = @('s3')
    'desktop'          = @('desktop')
    'packages'         = @('debian12', 'debian13', 'fedora')
}
$profiles['nextcloud'] = $profiles['nextcloud-apache'] + $profiles['nextcloud-nginx']

$containers = @{
    'servers'          = 'hoplix-test-servers'
    'nextcloud-apache' = 'hoplix-test-nextcloud'
    'nextcloud-fpm'    = 'hoplix-test-nextcloud-fpm'
    'nextcloud-nginx'  = 'hoplix-test-nextcloud-nginx'
    's3'               = 'hoplix-test-s3'
    'desktop'          = 'hoplix-test-desktop'
    'debian12'         = 'hoplix-test-debian12'
    'debian13'         = 'hoplix-test-debian13'
    'fedora'           = 'hoplix-test-fedora'
}

$stateFolders = @{
    'servers'          = '.hoplix-test-servers'
    'nextcloud-apache' = '.hoplix-test-nextcloud'
    'nextcloud-fpm'    = '.hoplix-test-nextcloud-nginx'
    'nextcloud-nginx'  = '.hoplix-test-nextcloud-nginx'
    's3'               = '.hoplix-test-s3'
    'desktop'          = '.hoplix-test-desktop'
}

$volumes = @{
    'nextcloud-apache' = @('nextcloud-apache-data')
    'nextcloud-fpm'    = @('nextcloud-nginx-data')
    's3'               = @('s3-meta', 's3-data')
}

$portDescriptions = @{
    'servers'          = 'SFTP/SCP 2222, keyboard-interactive 2223 (key + code) and 2224 (password + code), FTP/FTPES 2221, FTPS 2990, passive 40000-40019, WebDAV 2280 (HTTP) and 2443 (HTTPS), S3 (moto) 2900'
    'nextcloud-apache' = 'Nextcloud with Apache 2380 (HTTP) and 2381 (HTTPS)'
    'nextcloud-nginx'  = 'Nextcloud with nginx and PHP-FPM 2382 (HTTP) and 2383 (HTTPS)'
    's3'               = 'S3 (Garage) 2910'
    'desktop'          = 'RDP 3390'
}

# Selection

function Get-Services {
    if ($Profile -eq 'all') {
        return @($profiles.Values | ForEach-Object { $_ } | Select-Object -Unique)
    }
    return @($profiles[$Profile])
}

function Get-ProfileArguments {
    if ($Profile -eq 'all') {
        return @('--profile', '*')
    }
    return @('--profile', $Profile)
}

function Get-StateFolders {
    $folders = foreach ($service in Get-Services) {
        if ($stateFolders.ContainsKey($service)) {
            Join-Path $env:USERPROFILE $stateFolders[$service]
        }
    }
    return @($folders | Select-Object -Unique)
}

function Get-VolumeNames {
    $names = foreach ($service in Get-Services) {
        if ($volumes.ContainsKey($service)) {
            $volumes[$service] | ForEach-Object { "${project}_$_" }
        }
    }
    return @($names)
}

# Docker

function Invoke-Docker {
    & docker @args
    if ($LASTEXITCODE -ne 0) {
        throw "docker $($args[0]) failed with exit code $LASTEXITCODE"
    }
}

function Invoke-Compose {
    $profileArguments = Get-ProfileArguments
    Invoke-Docker compose --file $composeFile @profileArguments @args
}

function Assert-NoStandaloneContainers {
    foreach ($service in Get-Services) {
        $name = $containers[$service]
        if (-not (docker ps --all --quiet --filter "name=^$name$")) {
            continue
        }
        $labels = docker inspect --format '{{json .Config.Labels}}' $name | ConvertFrom-Json
        if ($labels.'com.docker.compose.project' -ne $project) {
            throw "The container $name was created outside the Compose project $project; migrate it first, see tests/servers/README.md"
        }
    }
}

# Environment

function Import-TestEnvironment {
    $names = @('.hoplix-test-servers', '.hoplix-test-nextcloud', '.hoplix-test-nextcloud-nginx', '.hoplix-test-s3')
    $count = 0
    $files = 0
    foreach ($name in $names) {
        $file = Join-Path (Join-Path $env:USERPROFILE $name) 'test.env'
        if (-not (Test-Path $file)) {
            continue
        }
        $files++
        foreach ($line in Get-Content -Encoding UTF8 $file) {
            if ($line -match '^([A-Z][A-Z0-9_]*)=(.*)$') {
                [Environment]::SetEnvironmentVariable($Matches[1], $Matches[2], 'Process')
                $count++
            }
        }
    }
    if ($files -eq 0) {
        throw 'No test.env exists yet; run: test-servers.ps1 start'
    }
    Write-Host "Set $count variables from $files test.env file(s) in this session."
}

function Show-Status {
    $services = @(Get-Services)
    Invoke-Compose ps --all @services
    foreach ($service in $services) {
        if ($portDescriptions.ContainsKey($service)) {
            Write-Host "Ports on 127.0.0.1 ($service): $($portDescriptions[$service])"
        }
    }
    foreach ($folder in Get-StateFolders) {
        Write-Host "Credentials: $folder"
    }
}

# Commands

function Start-Servers {
    Assert-NoStandaloneContainers
    foreach ($folder in Get-StateFolders) {
        New-Item -ItemType Directory -Force $folder | Out-Null
    }
    $services = @(Get-Services)
    Invoke-Compose up --detach --build --wait @services
    Show-Status
}

switch ($Command) {
    'start' {
        Start-Servers
    }
    'stop' {
        Assert-NoStandaloneContainers
        $services = @(Get-Services)
        Invoke-Compose stop @services
        Show-Status
    }
    'env' {
        Import-TestEnvironment
    }
    'status' {
        Show-Status
    }
    'rebuild' {
        Assert-NoStandaloneContainers
        $services = @(Get-Services)
        Invoke-Compose build --pull @services
        Invoke-Compose up --detach --wait --force-recreate @services
        Show-Status
    }
    'reset' {
        $services = @(Get-Services)
        $folders = Get-StateFolders
        $volumeNames = Get-VolumeNames
        $target = (@($services) + $volumeNames + $folders) -join ', '
        if ($PSCmdlet.ShouldProcess($target, 'Remove the containers, their data volumes and all generated credentials')) {
            Assert-NoStandaloneContainers
            Invoke-Compose rm --stop --force @services
            foreach ($volume in $volumeNames) {
                if (docker volume ls --quiet | Where-Object { $_ -eq $volume }) {
                    Invoke-Docker volume rm $volume | Out-Null
                }
            }
            foreach ($folder in $folders) {
                if (Test-Path $folder) {
                    Get-ChildItem -Force $folder | Remove-Item -Recurse -Force
                }
            }
            Start-Servers
        }
    }
}
