$ErrorActionPreference = 'Stop'
[Console]::InputEncoding = [Text.UTF8Encoding]::new($false)
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
function Write-Receipt($result) {
    [Console]::WriteLine(($result | ConvertTo-Json -Depth 6 -Compress))
    exit
}
function Reject-Control($code) {
    Write-Receipt @{ok=$false;error=$code;inspectAgain=$true}
}
function Get-ControlState($node) {
    $state = @{}
    $pattern = $null
    if ($node.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$pattern)) {
        $state.toggle = $pattern.Current.ToggleState.ToString()
    }
    if ($node.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern,[ref]$pattern)) {
        $state.selected = $pattern.Current.IsSelected
    }
    if ($node.TryGetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern,[ref]$pattern)) {
        $state.expansion = $pattern.Current.ExpandCollapseState.ToString()
    }
    return $state
}
function Find-WindowByTitle {
    $filter = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty,$request.title)
    $windows = [Windows.Automation.AutomationElement]::RootElement.FindAll([Windows.Automation.TreeScope]::Children,$filter)
    if ($windows.Count -ne 1) { Reject-Control 'window_missing_or_ambiguous' }
    $w = $windows[0]
    if ($w.Current.IsOffscreen -or !$w.Current.IsEnabled -or $w.Current.Name -cne $request.title) { Reject-Control 'window_unavailable' }
    return $w
}
function Test-VisibleName($text) {
    $filter = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty,$text)
    $e = $window.FindFirst([Windows.Automation.TreeScope]::Descendants,$filter)
    return ($null -ne $e -and !$e.Current.IsOffscreen -and !$e.Current.IsPassword)
}
try {
    $request = [Console]::In.ReadToEnd() | ConvertFrom-Json
    if (!$request.title -or $request.title -match '(?i)codex|password|credential|terminal|powershell|command prompt') { Reject-Control 'restricted_window' }
    $window = Find-WindowByTitle
    $process = Get-Process -Id $window.Current.ProcessId
    if ($process.ProcessName -match '^(codex.*|cmd|powershell.*|pwsh|windowsterminal|wt|conhost|openconsole|wsl|bash|sh|mintty|putty|wezterm.*|alacritty|keepass.*|1password|bitwarden|credentialuibroker|consent|regedit|taskmgr|mmc|devenv|code|cursor|explorer)$') { Reject-Control 'restricted_window' }
    $walker = [Windows.Automation.TreeWalker]::ControlViewWalker
    $queue = New-Object Collections.Queue
    $queue.Enqueue($window)
    $entries = New-Object Collections.ArrayList
    $sha = [Security.Cryptography.SHA256]::Create()
    $prefix = "$($process.Id)|$($process.StartTime.Ticks)|$($window.Current.NativeWindowHandle)|$($request.title)"
    $offset = [Math]::Max(0,[Math]::Min(200,[int]$request.offset))
    $count = 0
    $visited = 0
    $node = $null
    while ($queue.Count -gt 0 -and $visited -lt 500) {
        $item = $queue.Dequeue()
        $visited++
        if ($item.Current.IsPassword -or $item.Current.IsOffscreen) { continue }
        if ($item -ne $window) {
            $role = $item.Current.ControlType.ProgrammaticName.Split('.')[-1]
            $label = [string]$item.Current.Name
            if ($label.Length -gt 96) { $label = $label.Substring(0,96) }
            if (!$label) { $label = [string]$item.Current.AutomationId }
            if ($label -and $role -notin @('Pane','Group','Custom','Document','Window') -and $label -notmatch '(?i)password|passcode|secret|token|api.key') {
                $id = "$prefix|$($item.GetRuntimeId() -join '.')|$role|$label|$($item.Current.AutomationId)"
                $key = [BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($id)),0,10).Replace('-','')
                if ($request.operation -eq 'inspect') {
                    if ($count++ -ge $offset) {
                        [void]$entries.Add(@{target=$key;label=$label;role=$role;enabled=$item.Current.IsEnabled;state=(Get-ControlState $item)})
                        if ($entries.Count -ge 16) { break }
                    }
                } elseif ($key -ceq $request.target -and $label -ceq $request.label) {
                    $node = $item
                    break
                }
            }
        }
        $child = $walker.GetFirstChild($item)
        while ($null -ne $child -and $queue.Count + $visited -lt 500) {
            $queue.Enqueue($child)
            $child = $walker.GetNextSibling($child)
        }
    }
    if ($request.operation -eq 'inspect') {
        Write-Receipt @{ok=$true;untrusted=$true;controls=$entries;more=($entries.Count -ge 16 -and $offset -lt 200);process=$process.ProcessName}
    }
    if (!$node -or !$node.Current.IsEnabled -or $node.Current.IsPassword -or $node.Current.IsOffscreen -or
        $node.Current.ProcessId -ne $process.Id -or (Find-WindowByTitle).Current.NativeWindowHandle -ne $window.Current.NativeWindowHandle) {
        Reject-Control 'stale_control'
    }
    $before = Get-ControlState $node
    $verified = $false
    $issued = $false
    $expected = [string]$request.expectedName
    switch ($request.operation) {
        'set' {
            if ($role -ne 'Edit' -or !$request.value -or $request.value.Length -gt 500) { Reject-Control 'invalid_edit' }
            $p = $node.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern)
            if ($p.Current.IsReadOnly) { Reject-Control 'read_only' }
            $issued = $true
            $p.SetValue($request.value)
        }
        'toggle' {
            $p = $node.GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern)
            $issued = $true
            $p.Toggle()
        }
        'select' {
            $p = $node.GetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern)
            $issued = $true
            $p.Select()
        }
        {$_ -in @('expand','collapse')} {
            $p = $node.GetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern)
            $issued = $true
            if ($_ -eq 'expand') { $p.Expand() } else { $p.Collapse() }
        }
        'invoke' {
            if ($expected -and (Test-VisibleName $expected)) { Reject-Control 'expected_already_visible' }
            $p = $null
            if ($node.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$p)) {
                $issued = $true
                $p.Invoke()
            } elseif ($role -eq 'Button' -and $node.Current.ClassName -eq 'Button' -and $node.Current.NativeWindowHandle) {
                Add-Type 'using System;using System.Runtime.InteropServices; public static class NativeButton { [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h,int m,IntPtr w,IntPtr l); }'
                $handle = [IntPtr]$node.Current.NativeWindowHandle
                if (![Windows.Automation.Automation]::Compare($node,[Windows.Automation.AutomationElement]::FromHandle($handle))) { Reject-Control 'stale_control' }
                $issued = $true
                [void][NativeButton]::SendMessage($handle,245,[IntPtr]::Zero,[IntPtr]::Zero)
            } else { Reject-Control 'pattern_unavailable' }
        }
        default { Reject-Control 'invalid_operation' }
    }
    for ($i=0; $i -lt 12; $i++) {
        Start-Sleep -Milliseconds 80
        if ($request.operation -eq 'invoke') {
            if (!$expected) { break }
            $verified = Test-VisibleName $expected
        } else {
            $after = Get-ControlState $node
            $verified = switch ($request.operation) {
                'set' { $p.Current.Value -ceq $request.value }
                'toggle' { $after.toggle -and $after.toggle -ne $before.toggle }
                'select' { $after.selected }
                'expand' { $after.expansion -eq 'Expanded' }
                'collapse' { $after.expansion -eq 'Collapsed' }
            }
        }
        if ($verified) { break }
    }
    Write-Receipt @{ok=[bool]$verified;issued=$issued;verified=[bool]$verified;state=$after;inspectAgain=(!$verified)}
} catch {
    Write-Receipt @{ok=$false;issued=[bool]$issued;verified=$false;error='unavailable_or_changed';inspectAgain=$true}
}