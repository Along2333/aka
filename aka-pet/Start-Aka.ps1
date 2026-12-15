param(
    [string]$Endpoint,
    [string]$Model,
    [SecureString]$ApiKey
)
$ErrorActionPreference = 'Stop'
if (-not $Endpoint) { $Endpoint = Read-Host 'AKA_MODEL_URL' }
if (-not $Model) { $Model = Read-Host 'AKA_MODEL' }
if ($null -eq $ApiKey) { $ApiKey = Read-Host 'AKA_API_KEY' -AsSecureString }

$info = [System.Diagnostics.ProcessStartInfo]::new()
$info.UseShellExecute = $false
$info.FileName = Join-Path $PSScriptRoot 'Aka.exe'
$info.EnvironmentVariables['AKA_MODEL_URL'] = $Endpoint
$info.EnvironmentVariables['AKA_MODEL'] = $Model
$info.EnvironmentVariables['AKA_API_KEY'] = [System.Net.NetworkCredential]::new('', $ApiKey).Password
try {
    $child = [System.Diagnostics.Process]::Start($info)
    $child.Dispose()
} finally {
    $info.EnvironmentVariables.Remove('AKA_API_KEY')
}
