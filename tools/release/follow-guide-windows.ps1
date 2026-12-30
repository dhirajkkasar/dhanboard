# Follows START-HERE.txt for Windows in Windows PowerShell, step by step, as a new user would:
# check the download against SHA256SUMS, unpack it in an empty folder in the user folder, start
# the server, try the demo, come back to your own data, update, and start at sign-in. release.yml
# runs it on a Windows runner, on the same zip and SHA256SUMS that a release would publish.
# Usage: powershell -NoProfile -File tools\release\follow-guide-windows.ps1 <zip> <SHA256SUMS>
param(
  [Parameter(Mandatory = $true)][string]$Zip,
  [Parameter(Mandatory = $true)][string]$Sums
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$Zip = (Resolve-Path $Zip).Path
$Sums = (Resolve-Path $Sums).Path
# The address the server prints. (A browser reaches it as localhost too; Windows PowerShell's own
# web requests may try localhost's IPv6 address only, where the server does not listen.)
$base = 'http://127.0.0.1:8000'

function Test-Up {
  try { Invoke-WebRequest -UseBasicParsing -TimeoutSec 2 "$base/health" | Out-Null; $true } catch { $false }
}

# A line of the guide, typed into a new PowerShell window in this folder; waits for the server.
function Start-Window([string]$line) {
  $log = Join-Path $env:TEMP ("dhanboard-guide-" + [guid]::NewGuid())
  # Encoded, so the line reaches the new window exactly as typed, quotes and all.
  $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($line))
  $p = Start-Process powershell -ArgumentList @('-NoProfile', '-EncodedCommand', $encoded) -WorkingDirectory (Get-Location).Path `
    -NoNewWindow -PassThru -RedirectStandardOutput "$log.out" -RedirectStandardError "$log.err"
  for ($i = 0; $i -lt 60; $i++) {
    if (Test-Up) { return $p }
    if ($p.HasExited) { break }
    Start-Sleep -Milliseconds 500
  }
  # A function's output is its answer, so what explains the failure goes to the host.
  Write-Host "The window ended: $($p.HasExited)$(if ($p.HasExited) { ", with exit code $($p.ExitCode)" })"
  Write-Host (Get-Content "$log.out", "$log.err" -Raw -ErrorAction SilentlyContinue)
  Write-Host (Get-NetTCPConnection -LocalPort 8000 -ErrorAction SilentlyContinue | Format-Table -AutoSize LocalAddress, State, OwningProcess | Out-String)
  Write-Host (& curl.exe -sS -m 3 http://127.0.0.1:8000/health 2>&1 | Out-String)
  throw "The server did not start for: $line"
}

# Control-C in that window: the server, then the window.
function Stop-Window($p) {
  Get-CimInstance Win32_Process -Filter "ParentProcessId=$($p.Id)" |
    ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
  Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
  for ($i = 0; $i -lt 40 -and (Test-Up); $i++) { Start-Sleep -Milliseconds 250 }
  if (Test-Up) { throw 'The server is still running after Control-C' }
  Start-Sleep -Milliseconds 500
}

# Closing the window of a double-clicked file: everything it started.
function Stop-Tree($p) {
  & taskkill.exe /PID $p.Id /T /F | Out-Null
  for ($i = 0; $i -lt 40 -and (Test-Up); $i++) { Start-Sleep -Milliseconds 250 }
  if (Test-Up) { throw 'The server is still running after its window was closed' }
  Start-Sleep -Milliseconds 500
}

function Invoke-Dhan([string[]]$arguments) {
  $out = @(& .\dhan.exe @arguments)
  if ($LASTEXITCODE -ne 0) { throw "dhan.exe $arguments failed: $out" }
  $out
}

if (Test-Up) { throw 'Port 8000 is already in use' }
$data = Join-Path $env:LOCALAPPDATA 'Dhanboard'
$db = Join-Path $data 'dhanboard.db'
if (Test-Path $db) { throw "$db is there already: this check never touches a real database" }

'Checking the download'
$name = Split-Path $Zip -Leaf
$hash = (Get-FileHash $Zip -Algorithm SHA256).Hash
$listed = @(Get-Content $Sums | Where-Object { $_ -match ('^([0-9a-f]{64})  ' + [regex]::Escape($name) + '$') })
if ($listed.Count -ne 1) { throw "$name is not listed once in SHA256SUMS" }
if ($listed[0].Substring(0, 64).ToUpperInvariant() -cne $hash) { throw 'The checksum does not match SHA256SUMS' }
"  $hash matches SHA256SUMS"

'Unpacking in an empty folder inside the user folder'
$dir = Join-Path ([Environment]::GetFolderPath('UserProfile')) "dhanboard-guide-$PID"
New-Item -ItemType Directory $dir | Out-Null
Expand-Archive -Path $Zip -DestinationPath $dir
Set-Location (Join-Path $dir 'dhanboard')
"  " + ((Get-ChildItem -Force -Name | Sort-Object) -join ', ')

'Start: .\dhanboard-server.exe'
$w = Start-Window '.\dhanboard-server.exe'
$page = Invoke-WebRequest -UseBasicParsing "$base/"
if ($page.Content -notmatch '<div id="root">') { throw "The app is not served at $base" }
"  the app is served at $base"
Stop-Window $w
if (Test-Path dhanboard.db) { throw 'dhanboard.db was made in this folder' }
if (-not (Test-Path $db)) { throw "$db was not made" }
"  stopped; the data is in $data"

'Double-click: Start Dhanboard.cmd'
$w = Start-Window '& ".\Start Dhanboard.cmd"'
if (Test-Path dhanboard.db) { throw 'dhanboard.db was made in this folder' }
'  the app runs, on the same data'
Stop-Tree $w

'The demo: .\dhan.exe demo demo.db, then the server on demo.db'
Invoke-Dhan @('demo', 'demo.db') | Select-Object -Last 1
$w = Start-Window '$env:DHANBOARD_DB = "demo.db"; $env:INBOX_SYNC_ENABLED = "0"; .\dhanboard-server.exe'
$demo = @(Invoke-Dhan @('list', 'assets'))
if ($demo.Count -lt 10) { throw "dhan.exe list assets printed only $($demo.Count) lines for the demo" }
"  dhan.exe list assets: $($demo.Count) lines"
Stop-Window $w

'Your own data again, in a new window'
$w = Start-Window '.\dhanboard-server.exe'
$own = Invoke-RestMethod "$base/api/holdings"
if (@($own.holdings).Count -ne 0) { throw 'Your own database shows the demo holdings' }
'  your own database is empty, as expected'
Stop-Window $w

'Updating: copy dhanboard.db somewhere safe, unpack the new download, copy all its files over the old ones'
Copy-Item $db (Join-Path $dir 'dhanboard-safe.db')
$new = Join-Path $dir 'new'
Expand-Archive -Path $Zip -DestinationPath $new
Copy-Item (Join-Path $new 'dhanboard\*') . -Recurse -Force
$w = Start-Window '$env:DHANBOARD_DB = "demo.db"; $env:INBOX_SYNC_ENABLED = "0"; .\dhanboard-server.exe'
$after = @(Invoke-Dhan @('list', 'assets'))
Stop-Window $w
if (Compare-Object $demo $after) { throw 'The demo data changed across the update' }
"  after the update, dhan.exe list assets: $($after.Count) lines, the same as before"

"Start at sign-in: login_task.ps1 install, stop, start and remove"
function Invoke-LoginTask([string]$what) {
  $out = @(powershell -ExecutionPolicy Bypass -File .\login_task.ps1 $what)
  if ($LASTEXITCODE -ne 0) { throw "login_task.ps1 $what failed: $out" }
  "  $what`: $($out -join ' ')"
}
function Wait-Up([bool]$up) {
  for ($i = 0; $i -lt 60; $i++) { if ((Test-Up) -eq $up) { return }; Start-Sleep -Milliseconds 500 }
  throw "The server is $(if ($up) { 'not running' } else { 'still running' })"
}
Invoke-LoginTask 'install'
Wait-Up $true
$own = Invoke-RestMethod "$base/api/holdings"
if (@($own.holdings).Count -ne 0) { throw 'The task started the server on another database' }
'  the task runs the server on your own data'
Invoke-LoginTask 'stop'
Wait-Up $false
Invoke-LoginTask 'start'
Wait-Up $true
Invoke-LoginTask 'remove'
Wait-Up $false
if (Get-ScheduledTask -TaskName 'Dhanboard server' -ErrorAction SilentlyContinue) { throw 'The task is still there' }
'  removed, and the server stopped'

"Start at sign-in from the Imports page: on, started as a sign-in would, off"
function Set-AtLogin([bool]$on) {
  $body = @{ on = $on } | ConvertTo-Json -Compress
  $now = Invoke-RestMethod -Method Put -ContentType 'application/json' -Body $body -TimeoutSec 60 "$base/api/start-at-login"
  if ($now.on -ne $on) { throw "Start at sign-in was asked to be $on and is $($now.on): $($now.note)" }
  "  on: $($now.on)"
}
$w = Start-Window '.\dhanboard-server.exe'
Set-AtLogin $true
if (-not (Test-Up)) { throw 'Turning it on stopped the running server' }
Stop-Window $w
Invoke-LoginTask 'start'
Wait-Up $true
# Asked of the server the task started: it goes on running.
Set-AtLogin $false
Start-Sleep -Seconds 2
if (-not (Test-Up)) { throw 'Turning it off stopped the running server' }
if (Get-ScheduledTask -TaskName 'Dhanboard server' -ErrorAction SilentlyContinue) { throw 'The task is still there' }
Invoke-LoginTask 'remove'
Wait-Up $false

Set-Location ([Environment]::GetFolderPath('UserProfile'))
Remove-Item -Recurse -Force $dir
# Made by this check: it was not there at the start.
Remove-Item -Force "$db*"
"OK: $name follows START-HERE.txt on Windows: checksum, start, demo, own data, update, start at sign-in."
