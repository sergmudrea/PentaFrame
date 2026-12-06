# A ready PENTAFRAME farm as a virtual machine on this Windows computer
# (Windows 10 or 11, Home or Pro). VirtualBox (installed for you if missing) or
# VMware Workstation/Player. The VM joins your home network as its own computer
# and becomes the farm's first control node by itself.
#
# PowerShell as administrator:
#   irm https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-vm.ps1 | iex
# Options: $env:PF_HYPERVISOR = 'virtualbox' | 'vmware'; $env:PF_VM_RAM_MB, $env:PF_VM_CPUS.
# Remove (VirtualBox): VBoxManage unregistervm PENTAFRAME --delete

$ErrorActionPreference = 'Stop'
$Rel = 'https://github.com/sergmudrea/PentaFrame/releases/download/latest'
$Dir = Join-Path $env:USERPROFILE 'PENTAFRAME-VM'
$Name = 'PENTAFRAME'
$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) { throw 'Run PowerShell as administrator' }
New-Item -ItemType Directory -Force -Path $Dir | Out-Null

function Find-First([string[]]$paths) { foreach ($p in $paths) { if ($p -and (Test-Path $p)) { return $p } }; return $null }
$vbox = Find-First @("$env:ProgramFiles\Oracle\VirtualBox\VBoxManage.exe", "$env:VBOX_MSI_INSTALL_PATH\VBoxManage.exe")
$vmrun = Find-First @("${env:ProgramFiles(x86)}\VMware\VMware Workstation\vmrun.exe", "$env:ProgramFiles\VMware\VMware Workstation\vmrun.exe",
                      "${env:ProgramFiles(x86)}\VMware\VMware Player\vmrun.exe", "$env:ProgramFiles\VMware\VMware Player\vmrun.exe")
$hv = $env:PF_HYPERVISOR
if (-not $hv) { $hv = if ($vbox) { 'virtualbox' } elseif ($vmrun) { 'vmware' } else { 'virtualbox' } }
if ($hv -eq 'virtualbox' -and -not $vbox) {
  if (-not (Get-Command winget -ErrorAction SilentlyContinue)) { throw 'Install VirtualBox (virtualbox.org) or VMware Workstation, then run this again.' }
  Write-Host 'installing VirtualBox...'
  winget install -e --id Oracle.VirtualBox --accept-package-agreements --accept-source-agreements --silent
  $vbox = Find-First @("$env:ProgramFiles\Oracle\VirtualBox\VBoxManage.exe")
  if (-not $vbox) { throw 'VirtualBox did not install; install it from virtualbox.org and run this again.' }
}
if ($hv -eq 'vmware' -and -not $vmrun) { throw 'VMware Workstation/Player not found.' }
Write-Host "PENTAFRAME ready farm VM with $hv"

# Half of this computer for the farm (4..16 GB, 2+ threads); adjustable later.
$ramMb = [int]((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1MB)
$mem = if ($env:PF_VM_RAM_MB) { [int]$env:PF_VM_RAM_MB } else { [Math]::Min(16384, [Math]::Max(4096, [int]($ramMb / 2))) }
$cpus = if ($env:PF_VM_CPUS) { [int]$env:PF_VM_CPUS } else { [Math]::Max(2, [int]([Environment]::ProcessorCount / 2)) }

$tokenFile = Join-Path $Dir 'admin-token.txt'
if (Test-Path $tokenFile) { $token = (Get-Content $tokenFile -Raw).Trim() } else {
  $b = New-Object byte[] 24; [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($b)
  $token = -join ($b | ForEach-Object { $_.ToString('x2') })
  Set-Content -Path $tokenFile -Value $token -Encoding ascii
}

$vmdk = Join-Path $Dir 'pentaframe.vmdk'
if (-not (Test-Path $vmdk)) {
  $zip = Join-Path $Dir 'pentaframe-vm.zip'
  Write-Host 'downloading the farm VM (about 500 MB)...'
  Invoke-WebRequest -UseBasicParsing "$Rel/pentaframe-vm.zip" -OutFile $zip
  Expand-Archive -Path $zip -DestinationPath $Dir -Force
  Remove-Item $zip
}

# The network card the computer uses for the internet: the VM is bridged to it.
$idx = (Get-NetRoute -DestinationPrefix '0.0.0.0/0' | Sort-Object RouteMetric | Select-Object -First 1).InterfaceIndex
$nic = Get-NetAdapter -InterfaceIndex $idx
Write-Host "network: $($nic.Name) ($($nic.InterfaceDescription)); VM: $mem MB, $cpus threads"

if ($hv -eq 'virtualbox') {
  $exists = (& $vbox list vms) -match "`"$Name`""
  if (-not $exists) {
    & $vbox createvm --name $Name --ostype Debian_64 --register --basefolder $Dir | Out-Null
    & $vbox modifyvm $Name --memory $mem --cpus $cpus --firmware bios --ioapic on --graphicscontroller vmsvga --vram 16 `
      --nic1 bridged --bridgeadapter1 $nic.InterfaceDescription --nictype1 82540EM
    & $vbox storagectl $Name --name SATA --add sata --controller IntelAhci --portcount 1
    & $vbox storageattach $Name --storagectl SATA --port 0 --device 0 --type hdd --medium $vmdk
    # The admin token reaches the VM as its BIOS serial number (read once on first boot).
    & $vbox setextradata $Name 'VBoxInternal/Devices/pcbios/0/Config/DmiSystemSerial' "pftoken-$token"
  }
  & $vbox startvm $Name --type headless
  $start = "startvm $Name --type headless"
  $exe = $vbox
} else {
  $vmx = Join-Path $Dir 'pentaframe.vmx'
  $c = Get-Content $vmx | Where-Object { $_ -notmatch '^(memsize|numvcpus|guestinfo\.pf_token) =' }
  $c += "memsize = `"$mem`""; $c += "numvcpus = `"$cpus`""; $c += "guestinfo.pf_token = `"$token`""
  Set-Content -Path $vmx -Value $c -Encoding ascii
  $type = if ($vmrun -match 'Player') { 'player' } else { 'ws' }
  & $vmrun -T $type start $vmx nogui
  $start = "-T $type start `"$vmx`" nogui"
  $exe = $vmrun
}

# Start the VM with Windows (at your login).
$action = New-ScheduledTaskAction -Execute $exe -Argument $start
$trigger = New-ScheduledTaskTrigger -AtLogOn -User "$env:USERDOMAIN\$env:USERNAME"
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero)
Register-ScheduledTask -TaskName 'PENTAFRAME VM' -Action $action -Trigger $trigger -Settings $settings -Force | Out-Null
# A farm must not sleep on mains power.
powercfg /change standby-timeout-ac 0

Write-Host 'the VM is setting itself up (first start: 5-15 minutes, it downloads cluster images)...'
$url = 'https://pentaframe.local:7700/'
$ok = $false
for ($i = 0; $i -lt 180; $i++) {
  & curl.exe -sk -o NUL -m 5 "${url}healthz"
  if ($LASTEXITCODE -eq 0) { $ok = $true; break }
  Start-Sleep -Seconds 5
}
Write-Host ''
if ($ok) { Write-Host "PENTAFRAME farm is ready: $url" } else {
  Write-Host 'Still starting. In a few minutes open https://pentaframe.local:7700/'
  Write-Host '(if that name does not open: the VM runs without a window; open VirtualBox or VMware, select PENTAFRAME and choose Show: its screen prints the address. Or look for "pentaframe" in your router).'
}
Write-Host "  Admin token: $token   (also in $tokenFile)"
Write-Host '  Other computers join with the command in the panel (Farm settings); this one already lends the farm its VM.'
