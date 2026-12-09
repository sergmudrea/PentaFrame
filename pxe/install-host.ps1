# PENTAFRAME plugin for Windows: the computer joins the farm as a host.
# Its role (none / worker / control) is chosen in the panel; for a role the
# farm runs a small Debian VM here in Hyper-V that joins as an ordinary node.
#
# Run in PowerShell **as administrator**:
#   irm http://@SERVER@:8080/install-host.ps1 | iex
# Two ways to use a Windows computer, together or apart:
#   a) a farm VM here (Hyper-V): pick the role Worker or Control in the panel;
#   b) FULL MODE: Windows itself becomes a member the farm fully drives - commands in
#      PowerShell, programs in the background or on the screen, as SYSTEM. First:
#        $env:PF_FULL='1'      (only commands, no programs on the screen: PF_ALLOW_COMMANDS='1')
#      Without Hyper-V (Windows Home) or without a VM: also $env:PF_NO_VM='1'.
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

$full = $env:PF_FULL -eq '1'
if ($full) {
  Write-Host ''
  Write-Host '================ FULL MODE / ПОЛНЫЙ РЕЖИМ ================' -ForegroundColor Red
  Write-Host 'The farm administrator will be able to do ANYTHING on this computer:' -ForegroundColor Yellow
  Write-Host ' - run any command as SYSTEM (above administrator), install and delete programs and files;' -ForegroundColor Yellow
  Write-Host ' - start programs in the background and on the screen of whoever is logged on;' -ForegroundColor Yellow
  Write-Host ' - read what is on this disk. Everything is written in the farm log.' -ForegroundColor Yellow
  Write-Host 'Администратор фермы сможет делать на этом компьютере ВСЁ: команды от SYSTEM,' -ForegroundColor Yellow
  Write-Host 'установка и удаление программ, запуск программ в фоне и на экране, доступ к файлам.' -ForegroundColor Yellow
  Write-Host 'Use it for test machines and computers you own. Do not use it on a computer with someone else''s data.' -ForegroundColor Yellow
  if ($env:PF_ACCEPT_FULL -ne '1') {
    $ans = Read-Host 'Type FULL to agree / Введите FULL, чтобы согласиться'
    if ($ans -ne 'FULL') { throw 'Full mode was not accepted: nothing installed. Without $env:PF_FULL the computer joins as an ordinary host.' }
  }
  New-Item -ItemType Directory -Force -Path (Join-Path $Dir 'sessions') | Out-Null
}

# Hyper-V runs the farm VM. Windows Home has none: the computer is listed,
# and the panel says why it cannot take a role.
$hv = Get-WindowsOptionalFeature -Online -FeatureName Microsoft-Hyper-V -ErrorAction SilentlyContinue
$reboot = $false
if ($env:PF_NO_VM -eq '1') {
  Write-Host 'no farm VM on this computer (PF_NO_VM): it is listed and, in full mode, driven directly.'
} elseif (-not $hv) {
  Write-Warning 'Hyper-V is not available on this Windows edition (Home?): the computer will be listed but cannot run a farm VM.'
} elseif ($hv.State -ne 'Enabled') {
  Write-Host 'enabling Hyper-V (a reboot is needed once)...'
  Enable-WindowsOptionalFeature -Online -FeatureName Microsoft-Hyper-V -All -NoRestart | Out-Null
  $reboot = $true
}

# Start with Windows, as SYSTEM, restart on failure.
$extra = if ($full -or $env:PF_ALLOW_COMMANDS -eq '1') { ' --allow-commands' } else { '' }
if ($extra) { Write-Host 'The farm may run commands on this computer (PowerShell, as SYSTEM). Run this again without PF_FULL / PF_ALLOW_COMMANDS to switch it off.' }
$action = New-ScheduledTaskAction -Execute $Exe -Argument "--registry $Registry --log-file `"$Dir\agent.log`"$extra"
$trigger = New-ScheduledTaskTrigger -AtStartup
$principal = New-ScheduledTaskPrincipal -UserId 'SYSTEM' -LogonType ServiceAccount -RunLevel Highest
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable `
  -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1) -ExecutionTimeLimit ([TimeSpan]::Zero)
Register-ScheduledTask -TaskName 'PENTAFRAME agent' -Action $action -Trigger $trigger -Principal $principal `
  -Settings $settings -Force | Out-Null
# The owner's own laptop: at each logon the panel opens signed in as the owner, once the owner
# marked this computer in the panel ("My computer", with a 2FA code). Unmarked: it opens nothing.
$pact = New-ScheduledTaskAction -Execute $Exe -Argument "--registry $Registry --open-panel"
$ptrig = New-ScheduledTaskTrigger -AtLogOn
$pprin = New-ScheduledTaskPrincipal -GroupId 'S-1-5-32-545' -RunLevel Limited
Register-ScheduledTask -TaskName 'PENTAFRAME panel' -Action $pact -Trigger $ptrig -Principal $pprin -Force | Out-Null
# Never let the PC sleep while plugged in, or the farm VM freezes with it.
powercfg /change standby-timeout-ac 0
if (-not $reboot) { Start-ScheduledTask -TaskName 'PENTAFRAME agent' }

$code = & $Exe --pairing-code
Write-Host ''
Write-Host "done: the computer appears in the panel in a minute (pairing code $code)."
if ($full) { Write-Host 'FULL MODE: in the panel console write @<this computer> Get-Process, or start programs from Console -> Programs in windows.' -ForegroundColor Green }
Write-Host 'A farm VM here: choose its role in the panel (Worker or Control). Log: C:\ProgramData\Pentaframe\agent.log'
Write-Host 'Your own laptop? In the panel press "My computer" next to it (with a 2FA code): the panel then opens signed in at every logon.'
if ($reboot) { Write-Host 'Reboot now to finish enabling Hyper-V; the agent starts by itself after it.' }
Write-Host 'To leave the farm: Retire it in the panel (the VM is deleted), then:'
Write-Host "  Unregister-ScheduledTask -TaskName 'PENTAFRAME agent' -Confirm:`$false; Unregister-ScheduledTask -TaskName 'PENTAFRAME panel' -Confirm:`$false; Remove-Item -Recurse -Force '$Dir'"
Write-Host "  (switch full mode off but stay: run this installer again without PF_FULL)"
