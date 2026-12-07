# PENTAFRAME on a Windows computer, from scratch (Windows 10/11, Home or Pro).
# Runs Debian 13 in WSL2 (built into Windows) and sets up inside it:
#   agent (default) - the personal AI agent: chat in the browser, Open WebUI, Telegram;
#   farm            - the FIRST control node of a farm (Windows 11 22H2+, mirrored networking).
#
# PowerShell as administrator:
#   irm https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-windows.ps1 | iex
#   $env:PF_MODE='farm'; irm https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-windows.ps1 | iex
#
# Remove: wsl --unregister Pentaframe; Unregister-ScheduledTask -TaskName 'PENTAFRAME (WSL)'
# Every step and everything printed goes to %ProgramData%\Pentaframe\logs\install-windows-<date>.log

$ErrorActionPreference = 'Stop'
$Mode = if ($env:PF_MODE) { $env:PF_MODE.ToLower() } else { 'agent' }
$Rel = 'https://github.com/sergmudrea/PentaFrame/releases/download/latest'
$Repo = 'https://github.com/sergmudrea/PentaFrame'
$Dir = Join-Path $env:ProgramData 'Pentaframe'
$Distro = 'Pentaframe'
$LogDir = Join-Path $Dir 'logs'
$LogName = 'install-windows'

# --- Log: everything this script does and prints goes to a log file as well. ---
$ProgressPreference = 'SilentlyContinue'   # the progress bar makes downloads in Windows PowerShell 10x slower
New-Item -ItemType Directory -Force -Path $LogDir | Out-Null
$Log = Join-Path $LogDir ("$LogName-" + (Get-Date -Format 'yyyyMMdd-HHmmss') + '.log')
try { Start-Transcript -Path $Log -Force | Out-Null } catch { Write-Warning "no transcript: $_" }
$script:t0 = Get-Date
function Step([string]$msg) { Write-Host ('[{0:HH:mm:ss} +{1,4:N0}s] {2}' -f (Get-Date), ((Get-Date) - $script:t0).TotalSeconds, $msg) }
# Run a program, show and log every line it prints (stdout and stderr), fail on a non-zero exit code.
function Run([string]$exe, [string[]]$argv, [switch]$NoThrow) {
  Step ("> " + (Split-Path $exe -Leaf) + ' ' + ($argv -join ' '))
  $global:LASTEXITCODE = 0
  $eap = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
  try { & $exe @argv 2>&1 | ForEach-Object { Write-Host "    $(("$_") -replace "`0", '')" } } finally { $ErrorActionPreference = $eap }
  $code = $global:LASTEXITCODE
  if ($code) { Step "  exit code $code"; if (-not $NoThrow) { throw "$(Split-Path $exe -Leaf) failed (exit $code)" } }
}
function Download([string]$url, [string]$file) {
  Step "download $url"
  Invoke-WebRequest -UseBasicParsing $url -OutFile $file
  Step ('  {0:N0} MB -> {1}' -f ((Get-Item $file).Length / 1MB), $file)
}
Step "log: $Log"
Step ("Windows {0}, PowerShell {1}, user {2}\{3}, computer {4}" -f [Environment]::OSVersion.Version, $PSVersionTable.PSVersion, $env:USERDOMAIN, $env:USERNAME, $env:COMPUTERNAME)

try {
if ($Mode -notin @('agent', 'farm')) { throw "PF_MODE must be agent or farm, not '$Mode'" }

$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) { throw 'Run PowerShell as administrator' }
$build = [Environment]::OSVersion.Version.Build
Step "PENTAFRAME on Windows (build $build), mode: $Mode"

Step '1/5 WSL'
# 1. WSL2. A fresh install needs one reboot; setup continues by itself at the next logon.
$wslOk = $false
try { Run 'wsl.exe' @('--status') -NoThrow; $wslOk = ($LASTEXITCODE -eq 0) } catch { }
if (-not $wslOk) {
  Step 'installing WSL (Windows Subsystem for Linux)...'
  Run 'wsl.exe' @('--install', '--no-distribution')
  $again = "powershell -NoProfile -ExecutionPolicy Bypass -Command `"`$env:PF_MODE='$Mode'; irm $Rel/install-windows.ps1 | iex`""
  New-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\RunOnce' -Name 'PentaframeSetup' -Value $again -PropertyType String -Force | Out-Null
  Step 'Reboot now. After you log in, the setup continues by itself (run PowerShell as administrator if asked).'
  return
}
Run 'wsl.exe' @('--update') -NoThrow
Run 'wsl.exe' @('--version') -NoThrow

Step '2/5 WSL settings, firewall, power'
# 2. WSL settings: never stop the VM when idle; mirrored networking so the LAN reaches the farm.
$mirrored = $build -ge 22621
$cfgPath = Join-Path $env:USERPROFILE '.wslconfig'
$want = "[wsl2]`r`nvmIdleTimeout=-1`r`n" + $(if ($mirrored) { "networkingMode=mirrored`r`n" } else { '' })
if (-not (Test-Path $cfgPath)) {
  Set-Content -Path $cfgPath -Value $want -Encoding ascii
  Step "  wrote $cfgPath"
} elseif (-not (Select-String -Path $cfgPath -Pattern 'vmIdleTimeout' -Quiet)) {
  Step "  WARNING: $cfgPath exists: add under [wsl2]:  vmIdleTimeout=-1$(if ($mirrored) { ' and networkingMode=mirrored' })"
}
if (Test-Path $cfgPath) { Get-Content $cfgPath | ForEach-Object { Write-Host "    .wslconfig: $_" } }
if ($Mode -eq 'farm') {
  if (-not $mirrored) { throw 'farm mode needs Windows 11 22H2 or newer (mirrored networking). Use the agent mode, or a Linux computer as the control node.' }
  # Let the LAN in to the WSL VM (the Hyper-V firewall blocks it by default).
  try { Set-NetFirewallHyperVVMSetting -Name '{40E0AC32-46A5-438A-A0B2-2B479E8F2E90}' -DefaultInboundAction Allow } catch { Step "  WARNING: Hyper-V firewall: $_" }
  foreach ($p in @(7700, 8080, 6443, 51820, 51830)) {
    if (-not (Get-NetFirewallRule -DisplayName "PENTAFRAME $p" -ErrorAction SilentlyContinue)) {
      New-NetFirewallRule -DisplayName "PENTAFRAME $p" -Direction Inbound -LocalPort $p -Protocol $(if ($p -ge 51820) { 'UDP' } else { 'TCP' }) -Action Allow | Out-Null
      Step "  firewall: opened $p"
    }
  }
  # A control node must not sleep: not on mains power, not with the lid closed.
  Run 'powercfg' @('/change', 'standby-timeout-ac', '0')
  Run 'powercfg' @('/setacvalueindex', 'SCHEME_CURRENT', 'SUB_BUTTONS', 'LIDACTION', '0')
  Run 'powercfg' @('/setactive', 'SCHEME_CURRENT')
}

Step '3/5 Debian 13 in WSL'
# 3. Debian 13 with systemd, imported as its own distribution.
$have = (wsl.exe -l -q) -replace "`0", '' | Where-Object { $_.Trim() -eq $Distro }
if (-not $have) {
  $tar = Join-Path $Dir 'pentaframe-wsl-x86_64.tar.gz'
  Step 'downloading Debian for WSL...'
  Download "$Rel/pentaframe-wsl-x86_64.tar.gz" $tar
  Run 'wsl.exe' @('--import', $Distro, (Join-Path $Dir 'wsl'), $tar, '--version', '2')
} else { Step "  distribution $Distro already imported" }
Run 'wsl.exe' @('--shutdown')

# Everything run inside Linux is shown and logged line by line too.
function Inside([string]$cmd) { Run 'wsl.exe' @('-d', $Distro, '-u', 'root', '--', 'bash', '-lc', "$cmd 2>&1") }
Inside 'systemctl is-system-running --wait >/dev/null 2>&1 || true'
Inside "test -d /opt/pentaframe/.git || git clone -q --depth 1 $Repo /opt/pentaframe; cd /opt/pentaframe && git pull -q --ff-only || true"

Step "4/5 install the $Mode inside WSL"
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

Step '5/5 keep it running'
# 5. Keep it running while you are logged in (WSL stops a distribution nobody uses).
$action = New-ScheduledTaskAction -Execute 'wsl.exe' -Argument "-d $Distro -u root -- sleep infinity"
$trigger = New-ScheduledTaskTrigger -AtLogOn -User "$env:USERDOMAIN\$env:USERNAME"
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -Hidden
Register-ScheduledTask -TaskName 'PENTAFRAME (WSL)' -Action $action -Trigger $trigger -Settings $settings -Force | Out-Null
Start-ScheduledTask -TaskName 'PENTAFRAME (WSL)'
Step "  scheduled task 'PENTAFRAME (WSL)' keeps it running at logon"

Write-Host ''
Step "PENTAFRAME is running in WSL ($Mode)."
Step "  Panel:       $url"
Step "  Admin token: $token"
if ($Mode -eq 'agent') {
  Step '  Next: open the panel -> settings -> paste the DeepSeek key, write your first message.'
} else {
  Step '  Next: other computers join with the command shown in the panel (Settings); Windows ones with the plugin.'
  Step '  Note: it runs while you are logged in to Windows; keep the computer on mains power.'
}
} catch {
  Step "FAILED: $($_.Exception.Message)"
  Step "  at: $($_.InvocationInfo.PositionMessage -replace "`r?`n", ' ')"
  Step "Send this log when asking for help: $Log"
  throw
} finally {
  Step "log saved: $Log"
  try { Stop-Transcript | Out-Null } catch { }
}
