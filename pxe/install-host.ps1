# PENTAFRAME plugin for Windows: the computer joins the farm as a host.
# Its role (none / worker / control) is chosen in the panel; for a role the
# farm runs a small Debian VM here in Hyper-V that joins as an ordinary node.
#
# Run in PowerShell **as administrator**:
#   irm http://@SERVER@:8080/install-host.ps1 | iex
# To let the farm run commands here (the console's "@this-computer dir"), first:
#   $env:PF_ALLOW_COMMANDS='1'
#
# Needs Windows 10/11 Pro, Enterprise or Server (Hyper-V) and a wired
# connection to the farm switch. Remove: see the end of this file.

$ErrorActionPreference = 'Stop'
$Base = 'http://@SERVER@:8080'
$Registry = '@REGISTRY@'
$Dir = Join-Path $env:ProgramData 'Pentaframe'
$Exe = Join-Path $Dir 'pf-agent.exe'

$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) { throw 'Run PowerShell as administrator' }
Write-Host "PENTAFRAME: connecting $env:COMPUTERNAME to the farm at $Registry"

# Folder readable only by SYSTEM and administrators: it holds the node identity key.
New-Item -ItemType Directory -Force -Path $Dir | Out-Null
icacls $Dir /inheritance:r /grant:r 'SYSTEM:(OI)(CI)F' 'Administrators:(OI)(CI)F' | Out-Null

Invoke-WebRequest -UseBasicParsing "$Base/bin/pf-agent-windows-x86_64.exe" -OutFile $Exe
Invoke-WebRequest -UseBasicParsing "$Base/ca.crt" -OutFile (Join-Path $Dir 'ca.crt')
$fp = (Get-FileHash -Algorithm SHA256 (Join-Path $Dir 'ca.crt')).Hash.ToLower().Substring(0, 16)
Write-Host "farm CA fingerprint: $fp (compare with the panel, Settings)"

# Hyper-V runs the farm VM. Windows Home has none: the computer is listed,
# and the panel says why it cannot take a role.
$hv = Get-WindowsOptionalFeature -Online -FeatureName Microsoft-Hyper-V -ErrorAction SilentlyContinue
$reboot = $false
if (-not $hv) {
  Write-Warning 'Hyper-V is not available on this Windows edition (Home?): the computer will be listed but cannot run a farm VM.'
} elseif ($hv.State -ne 'Enabled') {
  Write-Host 'enabling Hyper-V (a reboot is needed once)...'
  Enable-WindowsOptionalFeature -Online -FeatureName Microsoft-Hyper-V -All -NoRestart | Out-Null
  $reboot = $true
}

# Start with Windows, as SYSTEM, restart on failure.
$extra = if ($env:PF_ALLOW_COMMANDS -eq '1') { ' --allow-commands' } else { '' }
if ($extra) { Write-Host 'The farm may run commands on this computer (PowerShell, as SYSTEM). Run this again without PF_ALLOW_COMMANDS to switch it off.' }
$action = New-ScheduledTaskAction -Execute $Exe -Argument "--registry $Registry --log-file `"$Dir\agent.log`"$extra"
$trigger = New-ScheduledTaskTrigger -AtStartup
$principal = New-ScheduledTaskPrincipal -UserId 'SYSTEM' -LogonType ServiceAccount -RunLevel Highest
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable `
  -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1) -ExecutionTimeLimit ([TimeSpan]::Zero)
Register-ScheduledTask -TaskName 'PENTAFRAME agent' -Action $action -Trigger $trigger -Principal $principal `
  -Settings $settings -Force | Out-Null
# Never let the PC sleep while plugged in, or the farm VM freezes with it.
powercfg /change standby-timeout-ac 0
if (-not $reboot) { Start-ScheduledTask -TaskName 'PENTAFRAME agent' }

$code = & $Exe --pairing-code
Write-Host ''
Write-Host "done: the computer appears in the panel in a minute (pairing code $code)."
Write-Host 'Choose its role there: Worker or Control. Log: C:\ProgramData\Pentaframe\agent.log'
if ($reboot) { Write-Host 'Reboot now to finish enabling Hyper-V; the agent starts by itself after it.' }
Write-Host 'To leave the farm: Retire it in the panel (the VM is deleted), then:'
Write-Host "  Unregister-ScheduledTask -TaskName 'PENTAFRAME agent' -Confirm:`$false; Remove-Item -Recurse -Force '$Dir'"
