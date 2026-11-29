[CmdletBinding()]
param(
    [ValidateSet('release', 'debug')]
    [string] $Configuration = 'release',

    [string] $WorkRoot = $env:TEMP,

    [string] $Output = (Join-Path $PSScriptRoot '..\assets'),

    [ValidateSet('en', 'de')]
    [string[]] $Languages = @('en', 'de'),

    [switch] $SkipBuild
)

$ErrorActionPreference = 'Stop'

# Helpers

function Invoke-Native([scriptblock] $Command) {
    $ErrorActionPreference = 'Continue'
    & $Command
}

# Build

$repository = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
if (-not $SkipBuild) {
    $arguments = @('build', '--locked', '-p', 'hoplix-app')
    if ($Configuration -eq 'release') { $arguments += '--release' }
    Push-Location $repository
    try {
        Invoke-Native { cargo @arguments }
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }
    } finally {
        Pop-Location
    }
}
$targetFolder = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $repository 'target' }
$exe = Join-Path $targetFolder "$Configuration\hoplix.exe"
if (-not (Test-Path $exe)) { throw "$exe does not exist" }

# Servers

Invoke-Native { & (Join-Path $PSScriptRoot 'test-servers.ps1') start -Profile servers }
$key = Join-Path $env:USERPROFILE '.hoplix-test-servers\id_ed25519'
if (-not (Test-Path $key)) { throw "$key does not exist" }

# Screenshots

$python = Get-Command py, python -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $python) { throw 'Python 3 is needed for scripts/screenshots.py' }
$pythonArguments = @()
if ($python.Name -like 'py*.exe' -and $python.Name -notlike 'python*') { $pythonArguments += '-3' }
$pythonArguments += @(
    '-I', (Join-Path $PSScriptRoot 'screenshots.py'),
    '--exe', $exe,
    '--output', (Resolve-Path $Output).Path,
    '--work-root', $WorkRoot,
    '--key', $key,
    '--languages'
) + $Languages
Invoke-Native { & $python.Source @pythonArguments }
if ($LASTEXITCODE -ne 0) { throw "screenshots.py failed with exit code $LASTEXITCODE" }
