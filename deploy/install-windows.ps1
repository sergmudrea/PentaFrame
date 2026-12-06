# PENTAFRAME on a Windows computer, from scratch (Windows 10/11, Home or Pro).
# Runs Debian 13 in WSL2 (built into Windows) and sets up inside it:
#   agent (default) - the personal AI agent: chat in the browser, Open WebUI, Telegram;
#   farm            - the FIRST control node of a farm (Windows 11 22H2+, mirrored networking).
#
# PowerShell as administrator:
#   irm https://github.com/sergmudrea/pentaframe-pre-model/releases/download/latest/install-windows.ps1 | iex
#   $env:PF_MODE='farm'; irm https://github.com/sergmudrea/pentaframe-pre-model/releases/download/latest/install-windows.ps1 | iex
#
# Remove: wsl --unregister Pentaframe; Unregister-ScheduledTask -TaskName 'PENTAFRAME (WSL)'

$ErrorActionPreference = 'Stop'
$Mode = if ($env:PF_MODE) { $env:PF_MODE.ToLower() } else { 'agent' }
$Rel = 'https://github.com/sergmudrea/pentaframe-pre-model/releases/download/latest'
$Repo = 'https://github.com/sergmudrea/pentaframe-pre-model'
$Dir = Join-Path $env:ProgramData 'Pentaframe'
$Distro = 'Pentaframe'
if ($Mode -notin @('agent', 'farm')) { throw "PF_MODE must be agent or farm, not '$Mode'" }

$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) { throw 'Run PowerShell as administrator' }
New-Item -ItemType Directory -Force -Path $Dir | Out-Null
$build = [Environment]::OSVersion.Version.Build
Write-Host "PENTAFRAME on Windows (build $build), mode: $Mode"

# 1. WSL2. A fresh install needs one reboot; setup continues by itself at the next logon.
$wslOk = $false
try { wsl.exe --status *> $null; $wslOk = ($LASTEXITCODE -eq 0) } catch { }
if (-not $wslOk) {
  Write-Host 'installing WSL (Windows Subsystem for Linux)...'
  wsl.exe --install --no-distribution
  $again = "powershell -NoProfile -ExecutionPolicy Bypass -Command `"`$env:PF_MODE='$Mode'; irm $Rel/install-windows.ps1 | iex`""
  New-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\RunOnce' -Name 'PentaframeSetup' -Value $again -PropertyType String -Force | Out-Null
  Write-Host 'Reboot now. After you log in, the setup continues by itself (run PowerShell as administrator if asked).'
  return
}
wsl.exe --update *> $null

# 2. WSL settings: never stop the VM when idle; mirrored networking so the LAN reaches the farm.
$mirrored = $build -ge 22621
$cfgPath = Join-Path $env:USERPROFILE '.wslconfig'
$want = "[wsl2]`r`nvmIdleTimeout=-1`r`n" + $(if ($mirrored) { "networkingMode=mirrored`r`n" } else { '' })
if (-not (Test-Path $cfgPath)) {
  Set-Content -Path $cfgPath -Value $want -Encoding ascii
} elseif (-not (Select-String -Path $cfgPath -Pattern 'vmIdleTimeout' -Quiet)) {
  Write-Warning "$cfgPath exists: add under [wsl2]:  vmIdleTimeout=-1$(if ($mirrored) { ' and networkingMode=mirrored' })"
}
if ($Mode -eq 'farm') {
  if (-not $mirrored) { throw 'farm mode needs Windows 11 22H2 or newer (mirrored networking). Use the agent mode, or a Linux computer as the control node.' }
  # Let the LAN in to the WSL VM (the Hyper-V firewall blocks it by default).
  try { Set-NetFirewallHyperVVMSetting -Name '{40E0AC32-46A5-438A-A0B2-2B479E8F2E90}' -DefaultInboundAction Allow } catch { Write-Warning "Hyper-V firewall: $_" }
  foreach ($p in @(7700, 8080, 6443, 51820)) {
    if (-not (Get-NetFirewallRule -DisplayName "PENTAFRAME $p" -ErrorAction SilentlyContinue)) {
      New-NetFirewallRule -DisplayName "PENTAFRAME $p" -Direction Inbound -LocalPort $p -Protocol $(if ($p -eq 51820) { 'UDP' } else { 'TCP' }) -Action Allow | Out-Null
    }
  }
  # A control node must not sleep: not on mains power, not with the lid closed.
  powercfg /change standby-timeout-ac 0
  powercfg /setacvalueindex SCHEME_CURRENT SUB_BUTTONS LIDACTION 0
  powercfg /setactive SCHEME_CURRENT
}

# 3. Debian 13 with systemd, imported as its own distribution.
$have = (wsl.exe -l -q) -replace "`0", '' | Where-Object { $_.Trim() -eq $Distro }
if (-not $have) {
  $tar = Join-Path $Dir 'pentaframe-wsl-x86_64.tar.gz'
  Write-Host 'downloading Debian for WSL...'
  Invoke-WebRequest -UseBasicParsing "$Rel/pentaframe-wsl-x86_64.tar.gz" -OutFile $tar
  wsl.exe --import $Distro (Join-Path $Dir 'wsl') $tar --version 2
  if ($LASTEXITCODE) { throw 'wsl --import failed' }
}
wsl.exe --shutdown

function Inside([string]$cmd) {
  wsl.exe -d $Distro -u root -- bash -lc $cmd
  if ($LASTEXITCODE) { throw "failed inside WSL: $cmd" }
}
Inside 'systemctl is-system-running --wait >/dev/null 2>&1 || true'
Inside "test -d /opt/pentaframe/.git || git clone -q --depth 1 $Repo /opt/pentaframe; cd /opt/pentaframe && git pull -q --ff-only || true"

# 4. The agent or the farm.
if ($Mode -eq 'agent') {
  $listen = if ($env:PF_LISTEN) { $env:PF_LISTEN } else { '127.0.0.1:8443' }
  Inside "cd /opt/pentaframe && LISTEN=$listen sh deploy/install-standalone.sh"
} else {
  Inside 'cd /opt/pentaframe && sh deploy/wsl-farm.sh'
}
# Written by the scripts inside: url=... and token=...
$info = @{}
foreach ($l in (wsl.exe -d $Distro -u root -- cat /etc/pf/panel.txt)) { $k, $v = $l -split '=', 2; if ($v) { $info[$k.Trim()] = $v.Trim() } }
$url = $info['url'] -replace '//127\.0\.0\.1:', '//localhost:'
$token = $info['token']

# 5. Keep it running while you are logged in (WSL stops a distribution nobody uses).
$action = New-ScheduledTaskAction -Execute 'wsl.exe' -Argument "-d $Distro -u root -- sleep infinity"
$trigger = New-ScheduledTaskTrigger -AtLogOn -User "$env:USERDOMAIN\$env:USERNAME"
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -Hidden
Register-ScheduledTask -TaskName 'PENTAFRAME (WSL)' -Action $action -Trigger $trigger -Settings $settings -Force | Out-Null
Start-ScheduledTask -TaskName 'PENTAFRAME (WSL)'

Write-Host ''
Write-Host "PENTAFRAME is running in WSL ($Mode)."
Write-Host "  Panel:       $url"
Write-Host "  Admin token: $token"
if ($Mode -eq 'agent') {
  Write-Host '  Next: open the panel -> settings -> paste the DeepSeek key, write your first message.'
} else {
  Write-Host '  Next: other computers join with the command shown in the panel (Settings); Windows ones with the plugin.'
  Write-Host '  Note: it runs while you are logged in to Windows; keep the computer on mains power.'
}
