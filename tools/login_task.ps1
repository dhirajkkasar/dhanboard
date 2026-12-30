# Starts Dhanboard's server when you sign in to Windows, so its schedule runs: prices and a
# snapshot daily, the statement check monthly from the 20th, and the backup. It is a Task
# Scheduler entry of your own, run as you, so it reaches Windows Credential Manager and shows
# notifications. (On macOS and Linux, login_agent.sh does the same.)
#
# In a download, this file sits beside dhanboard-server.exe: the server runs in that folder, with
# the .env there. Its database is found as at any other start. In the repository, build the
# server first (cargo build --release -p dhanboard-server); it then runs in the repository's folder.
#
# Usage, in PowerShell in this folder (the script is not signed, so Windows needs Bypass):
#   powershell -ExecutionPolicy Bypass -File .\login_task.ps1 install | remove | stop | start | where
# The Imports page uses enable, disable and status, which leave the running server alone.
param([Parameter(Position = 0)][string]$Command = '')
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$Name = 'Dhanboard server'
$Here = $PSScriptRoot
if (Test-Path -LiteralPath (Join-Path $Here 'dhanboard-server.exe') -PathType Leaf) {
  $Dir = $Here
  $Server = Join-Path $Here 'dhanboard-server.exe'
} else {
  $Dir = Split-Path -Parent $Here
  $Server = Join-Path $Dir 'target\release\dhanboard-server.exe'
}
$Logs = Join-Path $env:LOCALAPPDATA 'Dhanboard'
$Log = Join-Path $Logs 'dhanboard.log'
$Me = "$env:USERDOMAIN\$env:USERNAME"

# What the task runs: Windows PowerShell, hidden, with the schedule and the EPF months on (these
# win over .env), starting the server in its folder and adding its output to the log. Each path
# is a PowerShell string in single quotes, every kind of single quote doubled (PowerShell reads
# the curly ones as quotes too), so nothing in it is read as script.
function Get-TaskCommand {
  $q = { param($s) "'" + [System.Management.Automation.Language.CodeGeneration]::EscapeSingleQuotedStringContent($s) + "'" }
  "`$env:INBOX_SYNC_ENABLED = '1'; `$env:EPF_AUTOFILL_ON_STARTUP = '1'; " +
  "Set-Location -LiteralPath $(& $q $Dir); & $(& $q $Server) *>> $(& $q $Log)"
}

# The server this task started, found by its program's path: stopping the task alone would
# leave it running.
function Stop-Server {
  Get-Process -Name 'dhanboard-server' -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -eq $Server } |
    ForEach-Object { Stop-Process -Id $_.Id -Force }
}

function Get-Task { Get-ScheduledTask -TaskName $Name -TaskPath '\' -ErrorAction SilentlyContinue }

# Registers the task, for the next sign-in.
function Register-Server {
  # Task Scheduler reads %NAME% in a task's arguments as an environment variable.
  if ("$Dir$Logs".Contains('%')) {
    throw "The folder's path has % in it, which a scheduled task cannot hold. Move the folder (for example to $env:USERPROFILE\dhanboard) and try again."
  }
  if (-not (Test-Path -LiteralPath $Server -PathType Leaf)) {
    throw "No server found beside this file or in target\release. Build it first: cargo build --release -p dhanboard-server"
  }
  New-Item -ItemType Directory -Force -Path $Logs | Out-Null
  $action = New-ScheduledTaskAction -Execute 'powershell.exe' -WorkingDirectory $Dir `
    -Argument "-NoProfile -NonInteractive -WindowStyle Hidden -Command `"$((Get-TaskCommand).Replace('"', '\"'))`""
  $trigger = New-ScheduledTaskTrigger -AtLogOn -User $Me
  $principal = New-ScheduledTaskPrincipal -UserId $Me -LogonType Interactive -RunLevel Limited
  $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
    -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew `
    -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1)
  Register-ScheduledTask -TaskName $Name -TaskPath '\' -Action $action -Trigger $trigger `
    -Principal $principal -Settings $settings -Description 'Starts the Dhanboard server at sign-in.' -Force | Out-Null
}

switch ($Command) {
  'install' {
    Register-Server
    Start-ScheduledTask -TaskName $Name -TaskPath '\'
    "Installed. The server runs now and at each sign-in. Log: $Log"
  }
  'remove' {
    if (Get-Task) {
      Stop-ScheduledTask -TaskName $Name -TaskPath '\' -ErrorAction SilentlyContinue
      Unregister-ScheduledTask -TaskName $Name -TaskPath '\' -Confirm:$false
    }
    Stop-Server
    'Removed.'
  }
  'stop' {
    # Before running a development server on the same port.
    Stop-ScheduledTask -TaskName $Name -TaskPath '\'
    Stop-Server
    "Stopped until the next sign-in, or until you run this script with start."
  }
  'start' {
    Start-ScheduledTask -TaskName $Name -TaskPath '\'
    'Started.'
  }
  'enable' {
    # From the next sign-in; what runs now goes on.
    Register-Server
  }
  'disable' {
    if (Get-Task) { Unregister-ScheduledTask -TaskName $Name -TaskPath '\' -Confirm:$false }
  }
  'status' {
    # on, off or other (another folder's server).
    $task = Get-Task
    if (-not $task -or $task.State -eq 'Disabled') { 'off' }
    elseif (([string]$task.Actions[0].Arguments).Contains((Get-TaskCommand).Replace('"', '\"'))) { 'on' }
    else { 'other' }
  }
  'command' {
    # What the task runs.
    Get-TaskCommand
  }
  'where' {
    # The server and folder that install would use.
    "Task: $Name`nServer: $Server`nFolder: $Dir"
  }
  default {
    Write-Error 'Usage: powershell -ExecutionPolicy Bypass -File .\login_task.ps1 install | remove | stop | start | enable | disable | status | where' -ErrorAction Continue
    exit 2
  }
}
