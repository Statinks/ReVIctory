<#
.SYNOPSIS
  Sends commands to the bench of a running diagnostics build (VICTORY_BENCH=1).

.DESCRIPTION
  Talks to \\.\pipe\victory-bench (crates/victory-gpu/src/bench.rs has the
  protocol): each command is one line, each reply one line, "ok ..." or
  "err ...". Prints the replies; exits 1 if one was "err", 2 if the pipe is
  not there. Each command is a connection of its own, so a "stop" from
  another terminal gets through while -Wait polls.

  Commands: ping, mark <label>, end, stats, set <VICTORY_X> on|off,
  cheat <text>, shot <name>, run <plan file>, stop, status.

.EXAMPLE
  scripts\bench.ps1 ping
  scripts\bench.ps1 mark spot1-on
  scripts\bench.ps1 end
  scripts\bench.ps1 stats
  scripts\bench.ps1 -Lines 'set VICTORY_LAND_SKIP_WC off', 'mark off'
  scripts\bench.ps1 -Plan C:\plans\spot1.plan -Wait
#>
[CmdletBinding()]
param(
    [Parameter(Position = 0, ValueFromRemainingArguments = $true)]
    [string[]] $Command,
    # Several commands, one after another.
    [string[]] $Lines,
    # A plan file: sent as "run <full path>".
    [string] $Plan,
    # With -Plan: polls "status" until the plan is over, then prints the
    # segments it wrote (rows of segments.csv) and "stats".
    [switch] $Wait,
    [int] $TimeoutMs = 5000
)

$ErrorActionPreference = 'Stop'
$script:failed = $false

function Invoke-Bench([string] $line) {
    $pipe = New-Object System.IO.Pipes.NamedPipeClientStream('.', 'victory-bench', [System.IO.Pipes.PipeDirection]::InOut)
    try {
        try {
            $pipe.Connect($TimeoutMs)
        } catch {
            Write-Host "no bench pipe (a diagnostics build running with VICTORY_BENCH=1?): $($_.Exception.Message)"
            exit 2
        }
        $writer = New-Object System.IO.StreamWriter($pipe, (New-Object System.Text.UTF8Encoding($false)))
        $writer.NewLine = "`n"
        $writer.AutoFlush = $true
        $reader = New-Object System.IO.StreamReader($pipe, (New-Object System.Text.UTF8Encoding($false)))
        $writer.WriteLine($line)
        $reply = $reader.ReadLine()
        if ($null -eq $reply) { $reply = 'err the pipe closed' }
        if ($reply.StartsWith('err')) { $script:failed = $true }
        return $reply
    } finally {
        $pipe.Dispose()
    }
}

# The folder a status reply names (it is the last field).
function Get-BenchFolder([string] $status) {
    $at = $status.IndexOf(' folder=')
    if ($at -lt 0) { return $null }
    return $status.Substring($at + 8)
}

function Get-RowCount([string] $folder) {
    if (-not $folder) { return 0 }
    $csv = Join-Path $folder 'segments.csv'
    if (-not (Test-Path -LiteralPath $csv)) { return 0 }
    return @(Get-Content -LiteralPath $csv).Count
}

if ($Plan) {
    $full = (Resolve-Path -LiteralPath $Plan).ProviderPath
    $folder = Get-BenchFolder (Invoke-Bench 'status')
    $before = Get-RowCount $folder
    $reply = Invoke-Bench "run $full"
    Write-Output $reply
    if ($Wait -and $reply.StartsWith('ok')) {
        $last = ''
        while ($true) {
            Start-Sleep -Seconds 2
            $status = Invoke-Bench 'status'
            $shown = $status -replace ' folder=.*$', ''
            if ($shown -ne $last) { Write-Output $shown; $last = $shown }
            if ($status.StartsWith('ok idle') -or $status.StartsWith('err')) { break }
        }
        if ($status -match 'last_error=') { $script:failed = $true }
        $rows = @(if ($folder -and (Test-Path -LiteralPath (Join-Path $folder 'segments.csv'))) { Get-Content -LiteralPath (Join-Path $folder 'segments.csv') })
        if ($rows.Count -gt $before) {
            Write-Output $rows[0]
            if ($before -eq 0) { $before = 1 }
            $rows[$before..($rows.Count - 1)] | Write-Output
        }
        Write-Output (Invoke-Bench 'stats')
    }
} else {
    $all = @()
    if ($Command) { $all += ($Command -join ' ') }
    if ($Lines) { $all += $Lines }
    if ($all.Count -eq 0) { $all = @('ping') }
    foreach ($line in $all) { Write-Output (Invoke-Bench $line) }
}

if ($script:failed) { exit 1 }
exit 0
