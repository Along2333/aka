param(
    [string]$Endpoint,
    [string]$Model,
    [SecureString]$ApiKey,
    [string]$Profile,
    [string]$Executable = (Join-Path $PSScriptRoot 'aka-core.exe')
)
$ErrorActionPreference = 'Stop'
if (-not $Endpoint) { $Endpoint = Read-Host 'AKA_MODEL_URL' }
if (-not $Model) { $Model = Read-Host 'AKA_MODEL' }
if ($null -eq $ApiKey) { $ApiKey = Read-Host 'AKA_API_KEY' -AsSecureString }

# Allow an explicit identity profile across model endpoints, while preserving
# the legacy endpoint-hash mapping when -Profile is omitted.
if ($Profile) {
    if ($Profile -notmatch '^[A-Za-z0-9_-]{1,64}$') {
        throw "Invalid profile name: $Profile"
    }
    $profile = $Profile
} else {
    $hash = [System.Security.Cryptography.SHA256]::Create()
    try {
        $digest = $hash.ComputeHash([Text.Encoding]::UTF8.GetBytes($Endpoint))
        $profile = [BitConverter]::ToString($digest).Replace('-', '').Substring(0, 24)
    } finally {
        $hash.Dispose()
    }
}

$processInfo = [System.Diagnostics.ProcessStartInfo]::new()
$processInfo.UseShellExecute = $false
$processInfo.FileName = (Resolve-Path -LiteralPath $Executable).Path
$directory = Join-Path $PSScriptRoot "local-data\$profile"
$processInfo.Arguments = '--data-dir "' + $directory + '" --chat'
$processInfo.EnvironmentVariables['AKA_MODEL_URL'] = $Endpoint
$processInfo.EnvironmentVariables['AKA_MODEL'] = $Model
$processInfo.EnvironmentVariables['AKA_API_KEY'] = [System.Net.NetworkCredential]::new('', $ApiKey).Password
$child = [System.Diagnostics.Process]::Start($processInfo)
$processInfo.EnvironmentVariables.Remove('AKA_API_KEY')
try {
    $child.WaitForExit()
    if ($child.ExitCode -ne 0) { throw "aka-core exit $($child.ExitCode)" }
} finally {
    $child.Dispose()
}
