<#
.SYNOPSIS
Windows preflight for BetterStudio's live runs against Roblox Studio.

.DESCRIPTION
Checks what a live run (core/LIVE.md, sdk/cli/LIVE.md, sdk/cli/LIVE-LOOP.md,
adapters/filesystem/LIVE.md, adapters/studio/tests/LIVE.md, verification/LIVE.md) needs from the
Windows account that runs it, and says what to do when a check fails. Every path comes from that
account's environment; nothing names a user.

  studio-version    The Studio build installed for this account, Roblox's latest Windows build
                    (one request to Roblox's public version service; -Offline skips it), and any
                    running Studio older than the installed build.
  unquoted-path     Whether a file sits where Windows looks first when a program starts something
                    in your user folder without quotes: for C:\Users\First Last, a file named
                    C:\Users\First (or C:\Users\First.exe). Roblox's installer restarts itself that
                    way when it updates Studio, fails with error 193 ("not a valid Win32
                    application"), and Studio stays on its old build. Checked by looking for those
                    files, and by asking Windows to start a program that doesn't exist in the same
                    unquoted way (suspended, so nothing could run).
  studio-installer  What Studio's last update attempt logged, and a failed update still marked
                    as in progress.
  mcp-launcher      Which StudioMCP.exe BetterStudio starts: the one %LOCALAPPDATA%\Roblox\mcp.bat
                    names (through cmd.exe, as adapters/studio/src/connection/launch.rs does), or
                    BETTERSTUDIO_STUDIO_MCP when it is set.
  mcp-tools         Studio's MCP tool list against BetterStudio's tool contract
                    (adapters/studio/contract/studio-mcp-tools.json, decision 0007 rule 5): which
                    tools BetterStudio uses differ, and which BetterStudio features that turns off.
                    It asks the server for its tool list only and calls no tool.

Read-only, except -Fix. It never opens, saves or changes a place. It stops only the processes it
started, by their own process IDs. It exits 1 if any check FAILs, else 0.

.PARAMETER Fix
Rename each file the unquoted-path check finds to <name>.txt; nothing is deleted. It tries as
this user first. Files in C:\Users are usually owned by Administrators; for those, when this
PowerShell isn't elevated, Windows asks you to allow one elevated PowerShell that runs only the
Rename-Item commands printed first. Undo by renaming the file back (as an administrator if the
rename needed one).

.PARAMETER Contract
The tool contract to compare with. Default: ..\contract\studio-mcp-tools.json from this script.

.PARAMETER Offline
Don't ask Roblox's version service for the latest Studio build.

.PARAMETER SkipTools
Don't start Studio's MCP server (skips mcp-tools).

.PARAMETER SaveToolList
Also write the tool list to this JSON file, in the form of the recordings in
adapters/studio/tests/fixtures/tools/: each tool's name, inputSchema and annotations, and the
SHA-256 of its description instead of the text. Send it to whoever updates the tool contract.

.EXAMPLE
powershell -NoProfile -File adapters\studio\tests\windows-preflight.ps1

.EXAMPLE
powershell -NoProfile -File adapters\studio\tests\windows-preflight.ps1 -Fix
#>
[CmdletBinding()]
param(
    [switch]$Fix,
    [string]$Contract,
    [switch]$Offline,
    [switch]$SkipTools,
    [string]$SaveToolList
)

$ErrorActionPreference = 'Stop'
if (-not $Contract) { $Contract = Join-Path $PSScriptRoot '..\contract\studio-mcp-tools.json' }

# The Studio tools each BetterStudio feature calls: adapters/studio/src/contract.rs,
# Feature::tools (decision 0007 rule 5). Keep this table in step with it.
$FeatureTools = [ordered]@{
    'studio.probe/instances' = @('list_roblox_studios')
    'studio.probe/build'     = @('execute_luau')
    'studio.read'            = @('inspect_instance', 'search_game_tree')
    'studio.set_properties'  = @('execute_luau', 'inspect_instance', 'search_game_tree')
    'sync/script_readback'   = @('script_read', 'inspect_instance', 'search_game_tree')
    'studio.run_tests'       = @('list_roblox_studios', 'execute_luau', 'start_stop_play')
}

$script:Results = New-Object System.Collections.Generic.List[object]

function Add-Result {
    param([string]$Check, [string]$Status, [string]$Detail)
    $script:Results.Add([pscustomobject]@{ Check = $Check; Status = $Status; Detail = $Detail })
    $color = @{ 'PASS' = 'Green'; 'FAIL' = 'Red'; 'WARN' = 'Yellow'; 'INFO' = 'Gray'; 'NOT RUN' = 'DarkGray' }[$Status]
    Write-Host ('{0,-8} {1,-17} {2}' -f $Status, $Check, $Detail) -ForegroundColor $color
}

function Write-Note {
    param([string]$Text)
    Write-Host ('{0,-26}{1}' -f '', $Text)
}

function Test-Under {
    param([string]$Path, [string]$Root)
    if (-not $Path -or -not $Root) { return $false }
    $Root = $Root.TrimEnd('\')
    if (-not $Path.StartsWith($Root, [System.StringComparison]::OrdinalIgnoreCase)) { return $false }
    return ($Path.Length -eq $Root.Length -or $Path[$Root.Length] -eq '\')
}

# Paths as the person reads them, without this account's folder names.
function Show-Path {
    param([string]$Path)
    if (Test-Under $Path $env:LOCALAPPDATA) { return '%LOCALAPPDATA%' + $Path.Substring($env:LOCALAPPDATA.TrimEnd('\').Length) }
    if (Test-Under $Path $env:USERPROFILE) { return '%USERPROFILE%' + $Path.Substring($env:USERPROFILE.TrimEnd('\').Length) }
    return $Path
}

function Get-ExeVersion {
    param([string]$Path)
    if (-not $Path -or -not (Test-Path -LiteralPath $Path)) { return $null }
    # ProductVersion is text such as "0, 751, 0, 7511598"; the numeric fields hold 16 bits only.
    $text = (Get-Item -LiteralPath $Path).VersionInfo.ProductVersion
    if (-not $text) { return $null }
    $parts = @(($text -split '[,.]') | ForEach-Object { $_.Trim() } | Where-Object { $_ })
    try { return [version]($parts -join '.') } catch { return $null }
}

function Get-VersionFolder {
    param([string]$Path)
    if (-not $Path) { return $null }
    return Split-Path (Split-Path $Path -Parent) -Leaf
}

function Find-StudioExe {
    $content = $null
    try { $content = (Get-ItemProperty -LiteralPath 'HKCU:\Software\Roblox\RobloxStudio' -Name ContentFolder -ErrorAction Stop).ContentFolder } catch { }
    if ($content) {
        $exe = Join-Path (Split-Path $content.TrimEnd('\', '/') -Parent) 'RobloxStudioBeta.exe'
        if (Test-Path -LiteralPath $exe) { return $exe }
    }
    $open = $null
    try { $open = (Get-ItemProperty -LiteralPath 'HKCU:\Software\Classes\roblox-studio\shell\open\command' -ErrorAction Stop).'(default)' } catch { }
    if ($open -and $open -match '^"([^"]*RobloxStudioBeta\.exe)"' -and (Test-Path -LiteralPath $Matches[1])) { return $Matches[1] }
    return $null
}

# Every place Windows tries before the real program when a path with spaces is started without
# quotes: the text up to each space, as it is and with .exe added.
function Get-UnquotedCandidates {
    param([string[]]$Paths)
    $seen = @{}
    $out = New-Object System.Collections.Generic.List[string]
    foreach ($p in $Paths) {
        if (-not $p) { continue }
        $i = $p.IndexOf(' ')
        while ($i -gt 0) {
            $prefix = $p.Substring(0, $i)
            foreach ($c in @($prefix, ($prefix + '.exe'))) {
                if (-not $seen.ContainsKey($c)) { $seen[$c] = $true; $out.Add($c) }
            }
            $i = $p.IndexOf(' ', $i + 1)
        }
    }
    return , $out.ToArray()
}

function Initialize-UnquotedProbe {
    if ('BetterStudioPreflight.Unquoted' -as [type]) { return }
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;

namespace BetterStudioPreflight {
    public static class Unquoted {
        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        private struct StartupInfo {
            public int cb; public string lpReserved; public string lpDesktop; public string lpTitle;
            public int dwX; public int dwY; public int dwXSize; public int dwYSize;
            public int dwXCountChars; public int dwYCountChars; public int dwFillAttribute; public int dwFlags;
            public short wShowWindow; public short cbReserved2; public IntPtr lpReserved2;
            public IntPtr hStdInput; public IntPtr hStdOutput; public IntPtr hStdError;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct ProcessInformation {
            public IntPtr hProcess; public IntPtr hThread; public int dwProcessId; public int dwThreadId;
        }

        [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
        private static extern bool CreateProcessW(string lpApplicationName, StringBuilder lpCommandLine,
            IntPtr lpProcessAttributes, IntPtr lpThreadAttributes, bool bInheritHandles, uint dwCreationFlags,
            IntPtr lpEnvironment, string lpCurrentDirectory, ref StartupInfo lpStartupInfo,
            out ProcessInformation lpProcessInformation);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool TerminateProcess(IntPtr hProcess, uint uExitCode);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool CloseHandle(IntPtr hObject);

        // Starts commandLine with no application name, as a program that forgets the quotes does.
        // A process, if Windows makes one, is created suspended, so none of its code runs, and is
        // ended at once. Returns 0 when Windows started a program, otherwise its Win32 error code.
        public static int TryStart(string commandLine) {
            StartupInfo si = new StartupInfo();
            si.cb = Marshal.SizeOf(typeof(StartupInfo));
            ProcessInformation pi;
            const uint CreateSuspended = 0x00000004;
            const uint CreateNoWindow = 0x08000000;
            if (!CreateProcessW(null, new StringBuilder(commandLine), IntPtr.Zero, IntPtr.Zero, false,
                    CreateSuspended | CreateNoWindow, IntPtr.Zero, null, ref si, out pi)) {
                return Marshal.GetLastWin32Error();
            }
            TerminateProcess(pi.hProcess, 1);
            CloseHandle(pi.hThread);
            CloseHandle(pi.hProcess);
            return 0;
        }
    }
}
'@
}

function Test-UnquotedPath {
    param([string[]]$Roots)
    $candidates = Get-UnquotedCandidates $Roots
    $stray = @($candidates | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf })
    $code = $null
    # A program that doesn't exist, in a folder that doesn't exist, under this account's local
    # app data: Windows answers "not found" (2 or 3) unless something stands in the way first.
    if ($env:LOCALAPPDATA -and $env:LOCALAPPDATA.Contains(' ')) {
        $absent = Join-Path $env:LOCALAPPDATA ('betterstudio-preflight-' + [guid]::NewGuid().ToString('N') + '\absent.exe')
        try {
            Initialize-UnquotedProbe
            $code = [BetterStudioPreflight.Unquoted]::TryStart($absent)
        } catch {
            $code = -1
        }
    }
    return [pscustomobject]@{ Candidates = $candidates; Stray = $stray; Code = $code }
}

function Write-UnquotedResult {
    param($State)
    if ($State.Candidates.Count -eq 0) {
        Add-Result 'unquoted-path' 'PASS' "No spaces in this account's folders, so nothing can stand in for them."
        return
    }
    $codeOk = ($null -eq $State.Code -or $State.Code -eq 2 -or $State.Code -eq 3)
    if ($State.Stray.Count -eq 0 -and $codeOk) {
        $how = if ($null -eq $State.Code) { '' } else { " An unquoted start of a missing program gets Windows error $($State.Code) (not found), as it should." }
        Add-Result 'unquoted-path' 'PASS' ('No file at ' + (($State.Candidates | Select-Object -First 2) -join ' or ') + '.' + $how)
        return
    }
    $what = if ($State.Stray.Count) { 'A file is in the way: ' + ($State.Stray -join ', ') + '.' } else { 'No stray file found by name, but the start test failed.' }
    if ($State.Code -eq 0) { $how = 'Windows STARTED a program there instead of the real one (this test stopped it before it ran).' }
    elseif ($State.Code -eq 193) { $how = 'Windows tries it first and stops with error 193, "not a valid Win32 application".' }
    elseif ($State.Code -eq -1) { $how = 'The start test could not run here.' }
    elseif ($null -eq $State.Code) { $how = '' }
    else { $how = "The start test got Windows error $($State.Code)." }
    Add-Result 'unquoted-path' 'FAIL' "$what $how"
    Write-Note "A program that starts something in your user folder without quotes gets that file instead. Roblox's installer"
    Write-Note 'does this when it updates Studio (installer log: InstallerFailedToLaunchItself, error code 193).'
    Write-Note 'Fix: run this script again with -Fix, which renames the file to <name>.txt (nothing is deleted).'
}

function Invoke-UnquotedFix {
    param([string[]]$Stray)
    $renames = foreach ($s in $Stray) {
        $leaf = Split-Path $s -Leaf
        $newLeaf = $leaf + '.txt'
        if (Test-Path -LiteralPath (Join-Path (Split-Path $s -Parent) $newLeaf)) {
            $newLeaf = $leaf + '.' + (Get-Date -Format 'yyyyMMddHHmmss') + '.txt'
        }
        [pscustomobject]@{ Path = $s; NewName = $newLeaf }
    }
    Write-Host ''
    # First as this user: a file the user owns needs no administrator.
    $needAdmin = New-Object System.Collections.Generic.List[object]
    foreach ($r in $renames) {
        Write-Host "Fix: Rename-Item -LiteralPath '$($r.Path)' -NewName '$($r.NewName)'"
        try {
            Rename-Item -LiteralPath $r.Path -NewName $r.NewName -ErrorAction Stop
        } catch {
            Write-Host "  as this user: $($_.Exception.Message)"
            $needAdmin.Add($r)
        }
    }
    $principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
    if ($needAdmin.Count -and -not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        $commands = @($needAdmin | ForEach-Object {
                "Rename-Item -LiteralPath '{0}' -NewName '{1}'" -f ($_.Path -replace "'", "''"), ($_.NewName -replace "'", "''")
            }) -join '; '
        Write-Host 'That needs an administrator. Windows will ask you to allow Windows PowerShell to make changes;'
        Write-Host "the elevated PowerShell runs only this, then closes: $commands"
        try {
            $ps = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
            Start-Process -FilePath $ps -Verb RunAs -Wait -ArgumentList ('-NoProfile -Command "' + $commands + '"')
        } catch {
            Write-Host "Not renamed: $($_.Exception.Message)" -ForegroundColor Yellow
        }
    }
    foreach ($r in $renames) {
        $moved = Join-Path (Split-Path $r.Path -Parent) $r.NewName
        if (-not (Test-Path -LiteralPath $r.Path) -and (Test-Path -LiteralPath $moved)) {
            $as = ''
            if (@($needAdmin | Where-Object { $_.Path -eq $r.Path }).Count) { $as = ' (as an administrator)' }
            Write-Host "Renamed $($r.Path) to $moved. Undo$($as): Rename-Item -LiteralPath '$moved' -NewName '$(Split-Path $r.Path -Leaf)'"
        } else {
            Write-Host "Still there: $($r.Path)" -ForegroundColor Yellow
        }
    }
    Write-Host ''
}

# A schema as one string, without the keywords that only carry text for people (description,
# title) and with "required" sorted, as adapters/studio/src/contract.rs normalize() does.
function ConvertTo-CanonicalJson {
    param($Value, [switch]$NameMap)
    if ($null -eq $Value) { return 'null' }
    if ($Value -is [System.Management.Automation.PSCustomObject]) {
        [string[]]$keys = @($Value.PSObject.Properties | ForEach-Object { $_.Name })
        [Array]::Sort($keys, [StringComparer]::Ordinal)
        $parts = New-Object System.Collections.Generic.List[string]
        foreach ($k in $keys) {
            if (-not $NameMap -and ($k -eq 'description' -or $k -eq 'title')) { continue }
            $v = $Value.PSObject.Properties[$k].Value
            if ($NameMap) {
                $text = ConvertTo-CanonicalJson $v
            } elseif ($k -in @('properties', 'patternProperties', '$defs', 'definitions') -and $v -is [System.Management.Automation.PSCustomObject]) {
                $text = ConvertTo-CanonicalJson $v -NameMap
            } elseif ($k -eq 'required' -and $v -is [array]) {
                [string[]]$items = @($v | ForEach-Object { ConvertTo-CanonicalJson $_ })
                [Array]::Sort($items, [StringComparer]::Ordinal)
                $text = '[' + ($items -join ',') + ']'
            } else {
                $text = ConvertTo-CanonicalJson $v
            }
            $parts.Add((ConvertTo-Json -InputObject $k -Compress) + ':' + $text)
        }
        return '{' + ($parts -join ',') + '}'
    }
    if ($Value -is [array]) {
        $items = New-Object System.Collections.Generic.List[string]
        foreach ($item in $Value) { $items.Add((ConvertTo-CanonicalJson $item)) }
        return '[' + ($items -join ',') + ']'
    }
    return (ConvertTo-Json -InputObject $Value -Compress)
}

function Get-SchemaDiff {
    param($Live, $Expected)
    $notes = New-Object System.Collections.Generic.List[string]
    $lp = @(); if ($Live -and $Live.PSObject.Properties['properties']) { $lp = @($Live.properties.PSObject.Properties | ForEach-Object { $_.Name }) }
    $ep = @(); if ($Expected -and $Expected.PSObject.Properties['properties']) { $ep = @($Expected.properties.PSObject.Properties | ForEach-Object { $_.Name }) }
    $extra = @($lp | Where-Object { $ep -notcontains $_ })
    $gone = @($ep | Where-Object { $lp -notcontains $_ })
    if ($extra.Count) { $notes.Add('Studio adds ' + ($extra -join ', ')) }
    if ($gone.Count) { $notes.Add('Studio lacks ' + ($gone -join ', ')) }
    $lr = @(); if ($Live -and $Live.PSObject.Properties['required']) { $lr = @($Live.required) }
    $er = @(); if ($Expected -and $Expected.PSObject.Properties['required']) { $er = @($Expected.required) }
    $reqExtra = @($lr | Where-Object { $er -notcontains $_ })
    $reqGone = @($er | Where-Object { $lr -notcontains $_ })
    if ($reqExtra.Count) { $notes.Add('Studio also requires ' + ($reqExtra -join ', ')) }
    if ($reqGone.Count) { $notes.Add('Studio does not require ' + ($reqGone -join ', ')) }
    if ($notes.Count -eq 0) { $notes.Add("a property's type or options differ") }
    return ($notes -join '; ')
}

function Send-McpMessage {
    param($Process, [hashtable]$Message)
    $Process.StandardInput.WriteLine((ConvertTo-Json -InputObject $Message -Compress -Depth 10))
    $Process.StandardInput.Flush()
}

function Receive-McpResult {
    param($Process, [int]$Id, [int]$TimeoutSeconds)
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ($true) {
        $left = [int]($deadline - (Get-Date)).TotalMilliseconds
        if ($left -le 0) { throw "no answer to request $Id within $TimeoutSeconds s" }
        $read = $Process.StandardOutput.ReadLineAsync()
        if (-not $read.Wait($left)) { throw "no answer to request $Id within $TimeoutSeconds s" }
        $line = $read.Result
        if ($null -eq $line) { throw "the server closed its output before answering request $Id" }
        $message = $null
        try { $message = ConvertFrom-Json -InputObject $line } catch { continue }
        if ($message -and $message.PSObject.Properties['id'] -and "$($message.id)" -eq "$Id") {
            if ($message.PSObject.Properties['error']) {
                throw ('request {0} failed: {1}' -f $Id, (ConvertTo-Json -InputObject $message.error -Compress -Depth 5))
            }
            return $message.result
        }
    }
}

# Starts the server as BetterStudio would, asks for its tool list, and stops what it started.
function Get-StudioToolList {
    param([string]$Program, [string]$Arguments)
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $Program
    $psi.Arguments = $Arguments
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardInput = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.StandardOutputEncoding = New-Object System.Text.UTF8Encoding($false)
    $psi.StandardErrorEncoding = New-Object System.Text.UTF8Encoding($false)
    $proc = [System.Diagnostics.Process]::Start($psi)
    $proc.StandardInput.NewLine = "`n"
    $null = $proc.StandardError.ReadToEndAsync()
    $children = @()
    try {
        Send-McpMessage $proc @{ jsonrpc = '2.0'; id = 1; method = 'initialize'; params = @{
                protocolVersion = '2025-06-18'; capabilities = @{}
                clientInfo = @{ name = 'betterstudio-windows-preflight'; version = '1' }
            }
        }
        $init = Receive-McpResult $proc 1 30
        $children = @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $($proc.Id)" -ErrorAction SilentlyContinue)
        Send-McpMessage $proc @{ jsonrpc = '2.0'; method = 'notifications/initialized' }
        $tools = New-Object System.Collections.Generic.List[object]
        $cursor = $null
        $id = 2
        do {
            $params = @{}
            if ($cursor) { $params.cursor = $cursor }
            Send-McpMessage $proc @{ jsonrpc = '2.0'; id = $id; method = 'tools/list'; params = $params }
            $page = Receive-McpResult $proc $id 30
            foreach ($t in @($page.tools)) { $tools.Add($t) }
            $cursor = $null
            if ($page.PSObject.Properties['nextCursor']) { $cursor = $page.nextCursor }
            $id++
        } while ($cursor)
        $server = ''
        if ($init.PSObject.Properties['serverInfo'] -and $init.serverInfo) { $server = "$($init.serverInfo.name) $($init.serverInfo.version)" }
        $capabilities = $null
        if ($init.PSObject.Properties['capabilities']) { $capabilities = $init.capabilities }
        $serverInfo = $null
        if ($init.PSObject.Properties['serverInfo']) { $serverInfo = $init.serverInfo }
        return [pscustomobject]@{ Server = $server; ServerInfo = $serverInfo; Capabilities = $capabilities; Protocol = $init.protocolVersion; Tools = $tools.ToArray(); Children = $children }
    } finally {
        try { $proc.StandardInput.Close() } catch { }
        if (-not $proc.WaitForExit(5000)) {
            & (Join-Path $env:SystemRoot 'System32\taskkill.exe') /T /F /PID $proc.Id 2>&1 | Out-Null
            $null = $proc.WaitForExit(5000)
        }
        foreach ($c in $children) {
            $still = Get-Process -Id $c.ProcessId -ErrorAction SilentlyContinue
            if ($still -and $still.StartTime -le (Get-Date)) { Stop-Process -Id $c.ProcessId -Force -ErrorAction SilentlyContinue }
        }
    }
}

# ---------------------------------------------------------------------------------------------

$cv = Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
$release = ''
if ($cv.PSObject.Properties['DisplayVersion']) { $release = " ($($cv.DisplayVersion))" }
Write-Host ("BetterStudio Windows preflight, {0}. Windows build {1}.{2}{3}, PowerShell {4}." -f (Get-Date -Format 'yyyy-MM-dd HH:mm'), $cv.CurrentBuild, $cv.UBR, $release, $PSVersionTable.PSVersion)
Write-Host ''

# studio-version
$studioExe = Find-StudioExe
$installed = $null
if (-not $studioExe) {
    Add-Result 'studio-version' 'FAIL' 'No Roblox Studio for this Windows account (looked in HKCU\Software\Roblox\RobloxStudio and the roblox-studio link handler).'
} else {
    $installed = Get-ExeVersion $studioExe
    $where = "$installed in $(Get-VersionFolder $studioExe)"
    $latest = $null
    $latestError = $null
    if (-not $Offline) {
        try {
            [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
            $latest = Invoke-RestMethod -UseBasicParsing -TimeoutSec 20 -Uri 'https://clientsettings.roblox.com/v2/client-version/WindowsStudio64'
        } catch {
            $latestError = $_.Exception.Message
        }
    }
    $latestVersion = $null
    if ($latest -and $latest.version) { try { $latestVersion = [version]$latest.version } catch { } }
    if ($Offline) {
        Add-Result 'studio-version' 'INFO' "$where. Latest not checked (-Offline)."
    } elseif (-not $latestVersion) {
        Add-Result 'studio-version' 'INFO' "$where. Latest unknown: $latestError"
    } elseif ($installed -and $installed -ge $latestVersion) {
        Add-Result 'studio-version' 'PASS' "$where, Roblox's latest for Windows."
    } else {
        Add-Result 'studio-version' 'WARN' "$where; Roblox's latest for Windows is $latestVersion ($($latest.clientVersionUpload))."
        Write-Note 'Close Studio and open it again: it updates when it starts. If it stays old, see unquoted-path and studio-installer.'
        Write-Note 'After it updates, close it and open it once more: its MCP tools can change on that next start.'
    }
}
$running = @(Get-Process -Name RobloxStudioBeta -ErrorAction SilentlyContinue)
if ($running.Count -eq 0) {
    Add-Result 'studio-running' 'INFO' 'Studio is not running.'
} else {
    foreach ($p in $running) {
        $pv = $null
        try { $pv = Get-ExeVersion $p.Path } catch { }
        if ($installed -and $pv -and $pv -lt $installed) {
            Add-Result 'studio-running' 'WARN' "Studio (process $($p.Id)) still runs $($pv): close it and open Studio again to use $installed."
        } else {
            Add-Result 'studio-running' 'INFO' "Studio (process $($p.Id)) runs $pv, window '$($p.MainWindowTitle)'."
        }
    }
}

# unquoted-path
$longTemp = $null
try { $longTemp = (Get-Item -LiteralPath $env:TEMP).FullName } catch { }
$roots = @($env:USERPROFILE, $env:LOCALAPPDATA, $longTemp, $studioExe) | Where-Object { $_ }
$unquoted = Test-UnquotedPath $roots
Write-UnquotedResult $unquoted
if ($Fix -and $unquoted.Stray.Count) {
    Invoke-UnquotedFix $unquoted.Stray
    $unquoted = Test-UnquotedPath $roots
    Write-UnquotedResult $unquoted
} elseif ($Fix) {
    Write-Note '-Fix: nothing to rename.'
}

# studio-installer
$logDir = Join-Path $env:LOCALAPPDATA 'Roblox\logs'
$lastInstaller = Get-ChildItem -LiteralPath $logDir -Filter 'RobloxStudioInstaller_*.log' -ErrorAction SilentlyContinue | Sort-Object LastWriteTime | Select-Object -Last 1
if (-not $lastInstaller) {
    Add-Result 'studio-installer' 'INFO' 'No installer log in %LOCALAPPDATA%\Roblox\logs.'
} else {
    $when = $lastInstaller.LastWriteTime.ToString('yyyy-MM-dd HH:mm')
    $hit = Select-String -LiteralPath $lastInstaller.FullName -Pattern 'InstallerFailedToLaunchItself|failed to start client' | Select-Object -First 1
    if ($hit) {
        $code = '?'
        if ($hit.Line -match 'error code: (\d+)') { $code = $Matches[1] }
        $hint = ''
        if ($code -eq '193') { $hint = ' Error 193 is the unquoted-path problem above.' }
        if ($unquoted.Stray.Count -eq 0 -and $code -eq '193') { $hint = ' Error 193 is the unquoted-path problem; that check now passes, so the next update should work.' }
        Add-Result 'studio-installer' 'FAIL' "The last update attempt ($when, $($lastInstaller.Name)) stopped: the installer couldn't start its copy in %TEMP%\Roblox (error code $code).$hint"
    } else {
        Add-Result 'studio-installer' 'PASS' "The last installer run ($when, $($lastInstaller.Name)) logged no failure to restart itself."
    }
}
$statusFile = Join-Path $env:LOCALAPPDATA 'Roblox\RobloxStudioInstaller\InstallerInfo.log'
$lastStatus = Get-Content -LiteralPath $statusFile -Tail 1 -ErrorAction SilentlyContinue
if ($lastStatus -and $lastStatus -match '^(\d+)\s+IN_PROGRESS\s+(\d+)') {
    $since = [DateTimeOffset]::FromUnixTimeSeconds([int64]$Matches[1]).LocalDateTime.ToString('yyyy-MM-dd HH:mm')
    $installerProcess = Get-Process -Id ([int]$Matches[2]) -ErrorAction SilentlyContinue
    if (-not $installerProcess -or $installerProcess.ProcessName -notlike 'RobloxStudioInstaller*') {
        Add-Result 'studio-installer' 'WARN' "An update started $since is still marked in progress, but its installer (process $($Matches[2])) has exited."
        Write-Note "While that mark is recent, Studio skips its update at start ('an update is already in progress' in its log)."
        Write-Note 'Run the installer it uses instead: RobloxStudioInstaller.exe in the folder of RobloxStudioBeta.exe.'
    }
}

# mcp-launcher
$server = $null
$program = $null
$arguments = ''
if ($env:BETTERSTUDIO_STUDIO_MCP) {
    $program = $env:BETTERSTUDIO_STUDIO_MCP
    $server = $program
    Add-Result 'mcp-launcher' 'INFO' "BETTERSTUDIO_STUDIO_MCP is set, so BetterStudio starts $(Show-Path $program) instead of mcp.bat."
} else {
    $bat = Join-Path $env:LOCALAPPDATA 'Roblox\mcp.bat'
    if (-not (Test-Path -LiteralPath $bat)) {
        Add-Result 'mcp-launcher' 'FAIL' "No $(Show-Path $bat): BetterStudio starts Studio's MCP server through it."
    } else {
        $program = Join-Path $env:SystemRoot 'System32\cmd.exe'
        $arguments = '/c "' + $bat + '"'
        $text = Get-Content -LiteralPath $bat -Raw
        if ($text -match 'if exist "([^"]+StudioMCP\.exe)"' -and (Test-Path -LiteralPath $Matches[1])) {
            $server = $Matches[1]
        } elseif ($studioExe) {
            $server = Join-Path (Split-Path $studioExe -Parent) 'StudioMCP.exe'
        }
        if (-not $server -or -not (Test-Path -LiteralPath $server)) {
            Add-Result 'mcp-launcher' 'FAIL' "$(Show-Path $bat) names no StudioMCP.exe that exists."
        } elseif ($studioExe -and (Get-VersionFolder $server) -ne (Get-VersionFolder $studioExe)) {
            Add-Result 'mcp-launcher' 'WARN' "mcp.bat starts StudioMCP.exe from $(Get-VersionFolder $server), but the installed Studio is in $(Get-VersionFolder $studioExe)."
        } else {
            Add-Result 'mcp-launcher' 'PASS' "mcp.bat starts $(Show-Path $server), Studio's own."
        }
    }
}

# mcp-tools
if ($SkipTools) {
    Add-Result 'mcp-tools' 'NOT RUN' '-SkipTools.'
} elseif (-not $program) {
    Add-Result 'mcp-tools' 'NOT RUN' 'No MCP server to start (see mcp-launcher).'
} elseif (-not (Test-Path -LiteralPath $Contract)) {
    Add-Result 'mcp-tools' 'NOT RUN' "No tool contract at $Contract (give -Contract <repo>\adapters\studio\contract\studio-mcp-tools.json)."
} else {
    try {
        $list = Get-StudioToolList $program $arguments
        if ($SaveToolList) {
            $sha = [System.Security.Cryptography.SHA256]::Create()
            $recorded = foreach ($t in $list.Tools) {
                $entry = [ordered]@{ name = $t.name; inputSchema = $t.inputSchema }
                if ($t.PSObject.Properties['annotations']) { $entry.annotations = $t.annotations }
                if ($t.PSObject.Properties['description'] -and $null -ne $t.description) {
                    $hash = $sha.ComputeHash([System.Text.Encoding]::UTF8.GetBytes([string]$t.description))
                    $entry.description_sha256 = -join ($hash | ForEach-Object { $_.ToString('x2') })
                }
                [pscustomobject]$entry
            }
            $runningVersion = ''
            $firstStudio = @(Get-Process -Name RobloxStudioBeta -ErrorAction SilentlyContinue) | Select-Object -First 1
            if ($firstStudio) { $runningVersion = "$(Get-ExeVersion $firstStudio.Path)" }
            $record = [ordered]@{
                source       = [ordered]@{ what = "Studio $runningVersion, Windows build $($cv.CurrentBuild): $(@($list.Tools).Count) tools"; captured = (Get-Date).ToString('yyyy-MM-dd'); by = 'adapters/studio/tests/windows-preflight.ps1 -SaveToolList' }
                note         = 'Tool descriptions are left out (Roblox text, which the contract check ignores); description_sha256 is the SHA-256 of each original description''s UTF-8 text.'
                server_info  = $list.ServerInfo
                capabilities = $list.Capabilities
                tools        = @($recorded)
            }
            $json = ConvertTo-Json -InputObject $record -Depth 64
            [System.IO.File]::WriteAllText([System.IO.Path]::GetFullPath($SaveToolList), $json + "`n", (New-Object System.Text.UTF8Encoding($false)))
            Write-Note "Tool list saved to $(Show-Path ([System.IO.Path]::GetFullPath($SaveToolList)))."
        }
        $doc = Get-Content -LiteralPath $Contract -Raw | ConvertFrom-Json
        $rows = foreach ($name in @($doc.tools.PSObject.Properties | ForEach-Object { $_.Name })) {
            $expected = $doc.tools.$name.inputSchema
            $live = @($list.Tools | Where-Object { $_.name -eq $name }) | Select-Object -First 1
            if (-not $live) {
                [pscustomobject]@{ Tool = $name; Status = 'missing'; Note = 'Studio does not list it' }
            } elseif ((ConvertTo-CanonicalJson $live.inputSchema) -eq (ConvertTo-CanonicalJson $expected)) {
                [pscustomobject]@{ Tool = $name; Status = 'matches'; Note = '' }
            } else {
                [pscustomobject]@{ Tool = $name; Status = 'schema_changed'; Note = (Get-SchemaDiff $live.inputSchema $expected) }
            }
        }
        $broken = @($rows | Where-Object { $_.Status -ne 'matches' } | ForEach-Object { $_.Tool })
        $off = @($FeatureTools.Keys | Where-Object { $tools = $FeatureTools[$_]; @($tools | Where-Object { $broken -contains $_ }).Count -gt 0 })
        $head = "Server '$($list.Server)', protocol $($list.Protocol), $($list.Tools.Count) tools listed"
        if ($broken.Count -eq 0) {
            Add-Result 'mcp-tools' 'PASS' "$head; all $(@($rows).Count) tools BetterStudio uses match $(Split-Path $Contract -Leaf)."
        } else {
            Add-Result 'mcp-tools' 'FAIL' "$head; $($broken.Count) of $(@($rows).Count) tools BetterStudio uses differ from $(Split-Path $Contract -Leaf)."
            foreach ($r in @($rows | Where-Object { $_.Status -ne 'matches' })) { Write-Note "$($r.Tool): $($r.Status) ($($r.Note))" }
            if ($off.Count) { Write-Note ('BetterStudio turns off: ' + ($off -join ', ') + '.') }
            Write-Note 'If Studio is out of date, update it (studio-version). Then close Studio, open it again and run this again:'
            Write-Note 'Studio applies new settings on its next start, and its MCP tools change with them.'
            Write-Note 'If a current, restarted Studio still differs, the contract needs a new recording: send the list'
            Write-Note 'that -SaveToolList writes to whoever maintains adapters/studio/contract/.'
        }
    } catch {
        Add-Result 'mcp-tools' 'FAIL' "Couldn't get the tool list: $($_.Exception.Message)"
    }
}

$fails = @($script:Results | Where-Object { $_.Status -eq 'FAIL' }).Count
$warns = @($script:Results | Where-Object { $_.Status -eq 'WARN' }).Count
$passes = @($script:Results | Where-Object { $_.Status -eq 'PASS' }).Count
Write-Host ''
Write-Host ("{0} FAIL, {1} WARN, {2} PASS" -f $fails, $warns, $passes)
if ($fails -gt 0) { exit 1 }
exit 0
