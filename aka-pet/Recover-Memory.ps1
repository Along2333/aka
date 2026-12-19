# Merge two verified Memory ZIPs into a new, offline Aka Core profile.
param(
    [Parameter(Mandatory=$true)][string]$BackupZip,
    [Parameter(Mandatory=$true)][string]$CurrentZip,
    [Parameter(Mandatory=$true)][string]$NewProfile,
    [string]$CoreExe = (Join-Path $PSScriptRoot 'aka-core.exe')
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$utf8 = [System.Text.UTF8Encoding]::new($false, $true)
$constitution = 'workspace/CONSTITUTION.md'

function Read-ZipBytes($Entry, [long]$Limit) {
    if ($null -eq $Entry -or $Entry.Length -gt $Limit) { throw 'Missing or oversized archive entry.' }
    $stream = $Entry.Open()
    $buffer = New-Object byte[] ([int]$Entry.Length)
    $offset = 0
    try {
        while ($offset -lt $buffer.Length) {
            $n = $stream.Read($buffer, $offset, $buffer.Length - $offset)
            if ($n -eq 0) { throw 'Incomplete archive entry.' }
            $offset += $n
        }
        if ($stream.ReadByte() -ge 0) { throw 'Archive entry length mismatch.' }
    } finally { $stream.Dispose() }
    return ,$buffer
}

function Read-MemoryZip([string]$File) {
    $zip = [System.IO.Compression.ZipFile]::OpenRead((Resolve-Path -LiteralPath $File).Path)
    $items = [Collections.Generic.Dictionary[string,object]]::new([StringComparer]::OrdinalIgnoreCase)
    $docs = [Collections.Generic.Dictionary[string,string]]::new([StringComparer]::Ordinal)
    $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        if ($zip.Entries.Count -gt 10000) { throw 'Archive has too many entries.' }
        foreach ($entry in $zip.Entries) { $items.Add($entry.FullName, $entry) }
        $bytes = Read-ZipBytes $items['memory-backup.json'] (4MB)
        $manifest = ConvertFrom-Json -InputObject $utf8.GetString($bytes).TrimStart([char]0xFEFF)
        if ($manifest.version -ne 1 -or $null -eq $manifest.entries) { throw 'Unsupported Memory ZIP manifest.' }
        [long]$total = 0
        foreach ($row in $manifest.entries) {
            $name = $row.path
            if ($name -isnot [string] -or $name.Length -gt 512 -or
                $name -cnotmatch '^(workspace(?:/|$)|prompts(?:/|$)|intentions\.json$)' -or
                $name -match '(^|/)(\.{1,2}|\.git|\.env(?:\.[^/]*)?|blobs|attachments|media)(/|$)|^workspace/ueca/reports(/|$)|[\\:*?"<>|\x00-\x1f]|[. ](/|$)|//|/$' -or
                -not $seen.Add($name)) { throw 'Unsafe or duplicate Memory ZIP path.' }
            if ($row.directory -eq $true) {
                # Explicit directory slots are optional; accept them only if empty.
                $slot = $items[$name + '/']
                if ($null -ne $slot -and $slot.Length -ne 0) { throw 'Invalid archive directory entry.' }
                [void]$items.Remove($name + '/')
                continue
            }
            if ($name -notmatch '\.(md|txt|json|jsonl|gitignore|gitattributes)$' -or
                $row.sha256 -notmatch '^[a-fA-F0-9]{64}$') { throw 'Invalid Memory ZIP document.' }
            $item = $items[$name]
            if ($null -eq $item -or $item.FullName -cne $name -or $row.bytes -ne $item.Length) { throw 'ZIP manifest mismatch.' }
            $total += $item.Length
            if ($total -gt 64MB) { throw 'Archive exceeds the offline recovery size limit.' }
            $content = Read-ZipBytes $item (1MB)
            $digest = [BitConverter]::ToString($sha.ComputeHash($content)).Replace('-', '').ToLowerInvariant()
            if ($digest -ne $row.sha256) { throw "Archive integrity check failed: $name" }
            $docs.Add($name, $utf8.GetString($content))
            [void]$items.Remove($name)
        }
        [void]$items.Remove('memory-backup.json')
        if ($items.Count -ne 0 -or -not $docs.ContainsKey($constitution)) { throw 'Extra ZIP entries or missing identity.' }
        return ,$docs
    } finally { $zip.Dispose(); $sha.Dispose() }
}

# CurrentZip must be the newest verified backup from the SAME profile.
# Preserve current values on conflict; retain backup-only records alongside
# current corrections and withdrawals. Never copy chat stores or model keys.
$old = Read-MemoryZip $BackupZip
$current = Read-MemoryZip $CurrentZip
if ($old[$constitution] -cne $current[$constitution]) {
    throw 'Profile constitutions differ. Automatic recovery will not merge these identities.'
}
$identical = $old.Count -eq $current.Count
$sharedEvent = $false
foreach ($key in $old.Keys) {
    $same = $current.ContainsKey($key) -and ($old[$key] -ceq $current[$key])
    if (-not $same) { $identical = $false }
    if ($same -and $key -cmatch '^workspace/ueca/events/[^/]+\.json$') { $sharedEvent = $true }
}
if (-not $identical -and -not $sharedEvent) {
    throw 'No common unchanged event links these backups to the same profile.'
}
$allKeys = [Collections.Generic.Dictionary[string,string]]::new([StringComparer]::OrdinalIgnoreCase)
foreach ($key in $old.Keys) { $allKeys.Add($key, $key) }
foreach ($key in $current.Keys) {
    if ($allKeys.ContainsKey($key) -and $allKeys[$key] -cne $key) { throw 'Conflicting paths differ only by case.' }
    $allKeys[$key] = $key
    $old[$key] = $current[$key]
}
$destination = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($NewProfile)
$parent = [IO.Path]::GetDirectoryName($destination)
if ((Test-Path -LiteralPath $destination) -or -not (Test-Path -LiteralPath $parent -PathType Container)) {
    throw 'Specify a fresh directory with an existing parent; recovery never overwrites a profile.'
}
$exe = (Resolve-Path -LiteralPath $CoreExe).Path
$stage = Join-Path $parent ('.aka-m5-stage-' + [guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($stage)
$info = [Diagnostics.ProcessStartInfo]::new()
$info.FileName = $exe
$info.Arguments = '--data-dir "' + $stage + '"'
$info.UseShellExecute = $false
$info.CreateNoWindow = $true
$info.RedirectStandardInput = $true
$info.RedirectStandardOutput = $true
$info.StandardOutputEncoding = $utf8
foreach ($key in @('AKA_MODEL_URL','AKA_MODEL','AKA_API_KEY','AKA_SYSTEM_PROMPT','AKA_VISION_URL','AKA_VISION_MODEL','AKA_VISION_API_KEY')) {
    [void]$info.EnvironmentVariables.Remove($key)
}
$child = [Diagnostics.Process]::Start($info)
$request = 0
function Call-Core($Command) {
    $script:request++
    $line = ConvertTo-Json -Compress -Depth 15 -InputObject @{v=1; id=$script:request; command=$Command}
    $buf = $utf8.GetBytes($line + "`n")
    $child.StandardInput.BaseStream.Write($buf, 0, $buf.Length)
    $child.StandardInput.BaseStream.Flush()
    $read = $child.StandardOutput.ReadLineAsync()
    if (-not $read.Wait(15000) -or -not $read.Result) { throw 'Offline Core did not acknowledge the recovery command.' }
    $reply = ConvertFrom-Json $read.Result
    if ($reply.id -ne $script:request -or $reply.error) { throw "Offline Core rejected recovery: $($reply.error)" }
    return $reply.result
}
try {
    [long]$rev = 0
    # Individual documents were already size/hash validated. One per message
    # also bounds JSON escaping overhead regardless of the backup layout.
    foreach ($key in ($old.Keys | Sort-Object)) {
        $rev = (Call-Core @{op='write'; revision=$rev; documents=@(@{key=$key; text=$old[$key]})}).revision
    }
    $status = Call-Core @{op='status'}
    if ($status.count -ne $old.Count -or $status.revision -ne $rev) { throw 'Recovery read-back count mismatch.' }
    # Force the new Core to build the memory index before publishing the profile.
    $null = Call-Core @{op='memory'; action='recall'; query=''; }
    $child.StandardInput.Close()
    if (-not $child.WaitForExit(15000) -or $child.ExitCode -ne 0) { throw 'Offline Core did not shut down cleanly.' }
    [IO.Directory]::Move($stage, $destination)
    [pscustomobject]@{profile=$destination; documents=$status.count; revision=$rev; changedExistingProfile=$false} | ConvertTo-Json -Compress
} finally {
    if (-not $child.HasExited) { $child.Kill() }
    $child.Dispose()
}
