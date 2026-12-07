# A ready PENTAFRAME farm as a virtual machine on this Windows computer
# (Windows 10 or 11, Home or Pro). VirtualBox (installed for you if missing) or
# VMware Workstation/Player. The VM joins your home network as its own computer
# and becomes the farm's first control node by itself.
#
# PowerShell as your normal user (NOT as administrator: VirtualBox keeps the VMs of an
# elevated session apart, so the VM would not show up in the VirtualBox window):
#   irm https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-vm.ps1 | iex
# Options: $env:PF_HYPERVISOR = 'virtualbox' | 'vmware'; $env:PF_VM_RAM_MB, $env:PF_VM_CPUS;
#   $env:PF_DISK_GB = 96  - make the VM disk bigger (it only grows; the farm takes the space at its next start).
# Remove (VirtualBox): VBoxManage unregistervm PENTAFRAME --delete
# Run it again to update: the VM restarts and takes the latest programs; data stays.
# Every step and everything printed goes to %USERPROFILE%\PENTAFRAME-VM\logs\install-vm-<date>.log

$ErrorActionPreference = 'Stop'
$Rel = 'https://github.com/sergmudrea/PentaFrame/releases/download/latest'
$Dir = Join-Path $env:USERPROFILE 'PENTAFRAME-VM'
$Name = 'PENTAFRAME'
$LogDir = Join-Path $Dir 'logs'
$LogName = 'install-vm'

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
$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
# Elevated by choice ("Run as administrator") vs. always elevated (UAC off, or the built-in
# Administrator account): only the first one hides the VM from the normal VirtualBox window.
$lua = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System' -ErrorAction SilentlyContinue).EnableLUA
$builtin = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value -like '*-500'
$alwaysAdmin = ($lua -eq 0) -or $builtin
Step "  administrator: $admin; UAC: $(if ($lua -eq 0) { 'off' } else { 'on' }); built-in Administrator: $builtin"
if ($admin -and -not $alwaysAdmin -and $env:PF_ALLOW_ADMIN -ne '1') {
  # Started as administrator: run the same installer again in a normal (non-elevated) window
  # of this same user, so the VM shows up in the VirtualBox window.
  $again = "irm $Rel/install-vm.ps1 | iex"
  foreach ($k in 'PF_HYPERVISOR', 'PF_VM_RAM_MB', 'PF_VM_CPUS', 'PF_DISK_GB', 'PF_NO_CA') {
    $v = [Environment]::GetEnvironmentVariable($k); if ($v) { $again = "`$env:$k='$v'; " + $again }
  }
  Step '  started as administrator: opening a normal PowerShell window that continues the install'
  & runas.exe /trustlevel:0x20000 "powershell.exe -NoExit -ExecutionPolicy Bypass -Command $again"
  if ($LASTEXITCODE -eq 0) { Step '  continue in the new window; this one can be closed'; return }
  throw 'Run this in a normal PowerShell, not as administrator: VirtualBox hides the VMs of an elevated session from its window, so you could not see or stop the VM. (Installing VirtualBox asks for permission by itself.)'
}

Step '1/6 hypervisor'
function Find-First([string[]]$paths) { foreach ($p in $paths) { if ($p -and (Test-Path $p)) { return $p } }; return $null }
$vbox = Find-First @("$env:ProgramFiles\Oracle\VirtualBox\VBoxManage.exe", "$env:VBOX_MSI_INSTALL_PATH\VBoxManage.exe")
$vmrun = Find-First @("${env:ProgramFiles(x86)}\VMware\VMware Workstation\vmrun.exe", "$env:ProgramFiles\VMware\VMware Workstation\vmrun.exe",
                      "${env:ProgramFiles(x86)}\VMware\VMware Player\vmrun.exe", "$env:ProgramFiles\VMware\VMware Player\vmrun.exe")
Step "  VirtualBox: $(if ($vbox) { $vbox } else { 'not found' }); VMware: $(if ($vmrun) { $vmrun } else { 'not found' })"
$hv = $env:PF_HYPERVISOR
if (-not $hv) { $hv = if ($vbox) { 'virtualbox' } elseif ($vmrun) { 'vmware' } else { 'virtualbox' } }
if ($hv -eq 'virtualbox' -and -not $vbox) {
  if (-not (Get-Command winget -ErrorAction SilentlyContinue)) { throw 'Install VirtualBox (virtualbox.org) or VMware Workstation, then run this again.' }
  Step 'installing VirtualBox...'
  Run 'winget' @('install', '-e', '--id', 'Oracle.VirtualBox', '--accept-package-agreements', '--accept-source-agreements', '--silent')
  $vbox = Find-First @("$env:ProgramFiles\Oracle\VirtualBox\VBoxManage.exe")
  if (-not $vbox) { throw 'VirtualBox did not install; install it from virtualbox.org and run this again.' }
}
if ($hv -eq 'vmware' -and -not $vmrun) { throw 'VMware Workstation/Player not found.' }
if ($hv -eq 'virtualbox') { Run $vbox @('--version') } else { Step "  vmrun: $vmrun" }
Step "PENTAFRAME ready farm VM with $hv"

# Sizing from this computer: 1/3 of the threads (1/2 on machines with more than 8), at least 1;
# memory 1/3 of RAM, at least 2 GB, at most half the RAM (and 16 GB). PF_VM_RAM_MB / PF_VM_CPUS override.
$cs = Get-CimInstance Win32_ComputerSystem
$ramMb = [int]($cs.TotalPhysicalMemory / 1MB)
$threads = [Environment]::ProcessorCount
$cpuName = (Get-CimInstance Win32_Processor | Select-Object -First 1).Name
$cpus = if ($env:PF_VM_CPUS) { [int]$env:PF_VM_CPUS } elseif ($threads -gt 8) { [int][Math]::Floor($threads / 2) } else { [Math]::Max(1, [int][Math]::Floor($threads / 3)) }
$mem = if ($env:PF_VM_RAM_MB) { [int]$env:PF_VM_RAM_MB } else { [Math]::Min(16384, [Math]::Min([int]($ramMb / 2), [Math]::Max(2048, [int]($ramMb / 3)))) }
$mem = [int]([Math]::Floor($mem / 256) * 256)
Step "  this computer: $cpuName, $threads threads, $ramMb MB RAM; the VM gets $cpus threads, $mem MB"
if ($ramMb -lt 4096) { Step '  WARNING: less than 4 GB of RAM: the VM gets 2 GB and Windows will be tight.' }

# The disk the VM file will live on: HDD or SSD decides how VirtualBox writes to it.
$kind = 'unknown'
try {
  $letter = (Split-Path $Dir -Qualifier).TrimEnd(':')
  $dn = (Get-Partition -DriveLetter $letter | Select-Object -First 1).DiskNumber
  $pd = Get-PhysicalDisk | Where-Object { "$($_.DeviceId)" -eq "$dn" } | Select-Object -First 1
  $kind = switch ("$($pd.MediaType)") { 'HDD' { 'hdd' } 'SSD' { 'ssd' } default { 'unknown' } }
  if ($kind -eq 'unknown' -and "$($pd.BusType)" -eq 'NVMe') { $kind = 'ssd' }
  Step ('  disk {0}: {1} {2}, {3} -> {4}; free {5:N0} GB' -f "${letter}:", $pd.FriendlyName, $pd.BusType, $pd.MediaType, $kind, ((Get-PSDrive $letter).Free / 1GB))
} catch { Step "  disk type not detected ($($_.Exception.Message)); treated as HDD" }
$hdd = $kind -ne 'ssd'
if ($hdd) { Step '  HDD: VirtualBox caches and merges the VM''s writes in RAM (host I/O cache), fewer head seeks.' }
else { Step '  SSD: the VM reports freed space (TRIM) so the SSD wears less; the guest writes in batches.' }
Step '  Tip: add the PENTAFRAME-VM folder to your antivirus exclusions; scanning every write of a VM disk doubles the load.'

Step '2/6 admin token'
$tokenFile = Join-Path $Dir 'admin-token.txt'
if (Test-Path $tokenFile) { $token = (Get-Content $tokenFile -Raw).Trim(); Step "  kept the existing $tokenFile" } else {
  $b = New-Object byte[] 24; [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($b)
  $token = -join ($b | ForEach-Object { $_.ToString('x2') })
  Set-Content -Path $tokenFile -Value $token -Encoding ascii
  Step "  new token written to $tokenFile"
}

Step '3/6 VM disk'
$vmdk = Join-Path $Dir 'pentaframe.vmdk'
# A disk that was made bigger in VirtualBox lives as a .vdi (VirtualBox cannot grow a .vmdk).
$vdi = Join-Path $Dir 'pentaframe.vdi'
$wantGb = if ($env:PF_DISK_GB) { [int]$env:PF_DISK_GB } else { 0 }
if (-not (Test-Path $vmdk) -and -not (Test-Path $vdi)) {
  $zip = Join-Path $Dir 'pentaframe-vm.zip'
  Step 'downloading the farm VM (about 500 MB)...'
  Download "$Rel/pentaframe-vm.zip" $zip
  Step "unpacking $zip"
  Expand-Archive -Path $zip -DestinationPath $Dir -Force
  Remove-Item $zip
}
$disk = if (Test-Path $vdi) { $vdi } else { $vmdk }
Step ('  disk: {0} ({1:N0} MB on this computer)' -f $disk, ((Get-Item $disk).Length / 1MB))

Step '4/6 network'
# The network card the computer uses for the internet: the VM is bridged to it.
$idx = (Get-NetRoute -DestinationPrefix '0.0.0.0/0' | Sort-Object RouteMetric | Select-Object -First 1).InterfaceIndex
$nic = Get-NetAdapter -InterfaceIndex $idx
$ip = (Get-NetIPAddress -InterfaceIndex $idx -AddressFamily IPv4 -ErrorAction SilentlyContinue | Select-Object -First 1).IPAddress
Step "  card: $($nic.Name) ($($nic.InterfaceDescription)), $($nic.LinkSpeed), this computer $ip"
if ($nic.InterfaceDescription -match 'Wireless|Wi-?Fi|WLAN|802\.11') { Step '  note: Wi-Fi. Bridging over Wi-Fi works on most routers; if the VM gets no address, use a cable or tell us in an issue.' }

Step '5/6 create and start the VM'
if ($hv -eq 'virtualbox') {
  # The same VM listed twice in VirtualBox's own list (after a run as administrator: "same UUID
  # as an existing virtual machine" in the VirtualBox window). Close VirtualBox, keep one entry.
  $vbxml = Join-Path $(if ($env:VBOX_USER_HOME) { $env:VBOX_USER_HOME } else { Join-Path $env:USERPROFILE '.VirtualBox' }) 'VirtualBox.xml'
  if (Test-Path $vbxml) {
    $ids = @((Get-Content $vbxml) | ForEach-Object { if ($_ -match '<MachineEntry uuid="\{([^}]+)\}"') { $Matches[1] } })
    if ($ids.Count -ne @($ids | Select-Object -Unique).Count) {
      Step '  VirtualBox lists the VM twice: closing VirtualBox and keeping one entry (the VM and its data stay)'
      Get-Process VirtualBox, VirtualBoxVM, VBoxHeadless, VBoxSVC -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
      Start-Sleep -Seconds 3
      Copy-Item $vbxml "$vbxml.pf-backup" -Force
      $seen = @{}
      $keep = (Get-Content $vbxml) | Where-Object { if ($_ -match '<MachineEntry uuid="\{([^}]+)\}"') { if ($seen[$Matches[1]]) { $false } else { $seen[$Matches[1]] = 1; $true } } else { $true } }
      [IO.File]::WriteAllLines($vbxml, [string[]]$keep)
      Step "  fixed $vbxml (backup: $vbxml.pf-backup)"
    }
  }
  $vms = & $vbox list vms 2>&1
  $vms | ForEach-Object { Write-Host "    $_" }
  # A broken registration ("<inaccessible>", or "same UUID as an existing virtual machine" in the
  # VirtualBox window, e.g. after a run as administrator): forget it, the files stay.
  foreach ($l in $vms) { if ("$l" -match '^"<inaccessible>" \{([0-9a-f-]+)\}') { Run $vbox @('unregistervm', $Matches[1]) -NoThrow } }
  $vms = & $vbox list vms 2>&1
  $exists = $vms -match "`"$Name`""
  $vboxFile = Join-Path (Join-Path $Dir $Name) "$Name.vbox"
  if (-not $exists -and (Test-Path $vboxFile)) {
    # The VM's files are here but VirtualBox forgot it: register the same VM again (data kept).
    Run $vbox @('registervm', $vboxFile) -NoThrow
    $exists = (& $vbox list vms 2>&1) -match "`"$Name`""
    if ($exists) { Step "  registered the existing VM again: $vboxFile" }
  }
  if (-not $exists) {
    Run $vbox @('createvm', '--name', $Name, '--ostype', 'Debian_64', '--register', '--basefolder', $Dir)
    Run $vbox @('modifyvm', $Name, '--memory', "$mem", '--cpus', "$cpus", '--firmware', 'bios', '--ioapic', 'on', '--graphicscontroller', 'vmsvga', '--vram', '16',
      '--nic1', 'bridged', '--bridgeadapter1', $nic.InterfaceDescription, '--nictype1', '82540EM',
      '--uart1', '0x3F8', '4', '--uartmode1', 'file', (Join-Path $LogDir 'vm-console.log'))
    Run $vbox @('storagectl', $Name, '--name', 'SATA', '--add', 'sata', '--controller', 'IntelAhci', '--portcount', '1')
    Run $vbox @('storageattach', $Name, '--storagectl', 'SATA', '--port', '0', '--device', '0', '--type', 'hdd', '--medium', $disk)
    # The admin token reaches the VM as its BIOS serial number (read once on first boot).
    Step '> VBoxManage setextradata PENTAFRAME DmiSystemSerial pftoken-<token>'
    & $vbox setextradata $Name 'VBoxInternal/Devices/pcbios/0/Config/DmiSystemSerial' "pftoken-$token"
    if ($LASTEXITCODE) { throw "VBoxManage setextradata failed (exit $LASTEXITCODE)" }
  } else {
    # Running this again is the update: the VM restarts and takes the latest programs at start
    # (pf-update); its data, settings and cluster stay.
    Step "  VM $Name already exists: restarting it so it updates itself"
    if ("$((& $vbox showvminfo $Name --machinereadable) -match '^VMState=')" -match 'running') {
      Run $vbox @('controlvm', $Name, 'acpipowerbutton') -NoThrow
      for ($w = 0; $w -lt 60 -and "$((& $vbox showvminfo $Name --machinereadable) -match '^VMState=')" -match 'running|stopping'; $w++) { Start-Sleep -Seconds 2 }
      if ("$((& $vbox showvminfo $Name --machinereadable) -match '^VMState=')" -match 'running') { Run $vbox @('controlvm', $Name, 'poweroff') -NoThrow; Start-Sleep -Seconds 2 }
    }
  }
  $info = & $vbox showvminfo $Name --machinereadable
  $state = $info -match '^VMState='
  Step "  $state"
  if ("$state" -notmatch 'running') {
    # Sizing and disk settings for this computer (also updates a VM made by an older installer).
    Run $vbox @('modifyvm', $Name, '--memory', "$mem", '--cpus', "$cpus", '--uart1', '0x3F8', '4', '--uartmode1', 'file', (Join-Path $LogDir 'vm-console.log')) -NoThrow
    # USB ports in the VM: USB 3 (xHCI), else USB 1.1 (no Extension Pack needed). No catch-all
    # filter: it would take this computer's own keyboard and mouse. A device goes to the VM from
    # the VirtualBox window (Devices -> USB) or by a filter: VBoxManage usbfilter add 0 --target PENTAFRAME --name x --vendorid XXXX
    # The VM's clock in UTC (Linux expects it; two-factor codes need the right time).
    Run $vbox @('modifyvm', $Name, '--rtcuseutc', 'on') -NoThrow
    Run $vbox @('modifyvm', $Name, '--usbxhci', 'on') -NoThrow
    if ($LASTEXITCODE) { Run $vbox @('modifyvm', $Name, '--usbohci', 'on') -NoThrow; Step '  USB 1.1 ports on (USB 3 needs the VirtualBox Extension Pack)' } else { Step '  USB 3 ports on' }
    if ($wantGb -gt 0) {
      # A bigger disk: the space is taken on this computer only as the farm fills it.
      $capMb = 0; foreach ($l in (& $vbox showmediuminfo disk $disk)) { if ($l -match '^Capacity:\s+(\d+)\s+MBytes') { $capMb = [int64]$Matches[1] } }
      $freeGb = try { [int]((Get-PSDrive (Split-Path $Dir -Qualifier).TrimEnd(':')).Free / 1GB) } catch { 0 }
      Step "  disk now $([int]($capMb / 1024)) GB, asked for $wantGb GB; free on this computer: $freeGb GB"
      if ($wantGb * 1024 -le $capMb) { Step '  the disk is already that big (a disk only grows)' }
      elseif ($freeGb -and ($wantGb - $capMb / 1024) -gt $freeGb) { Step "  NOT resized: this computer has only $freeGb GB free; free some space or ask for less" }
      else {
        if ($disk -eq $vmdk) {
          Step '  one-time: copying the disk to the VDI format VirtualBox can grow (a few minutes; the copy needs as much free space as the disk uses)'
          Run $vbox @('clonemedium', 'disk', $vmdk, $vdi, '--format', 'VDI')
          Run $vbox @('storageattach', $Name, '--storagectl', 'SATA', '--port', '0', '--device', '0', '--type', 'hdd', '--medium', $vdi)
          Run $vbox @('closemedium', 'disk', $vmdk, '--delete') -NoThrow
          $disk = $vdi
        }
        Run $vbox @('modifymedium', 'disk', $disk, '--resize', "$($wantGb * 1024)")
        Step "  disk grown to $wantGb GB: the farm takes the new space at its start"
      }
    }
    Run $vbox @('storagectl', $Name, '--name', 'SATA', '--hostiocache', $(if ($hdd) { 'on' } else { 'off' })) -NoThrow
    Run $vbox @('storageattach', $Name, '--storagectl', 'SATA', '--port', '0', '--device', '0', '--type', 'hdd', '--medium', $disk,
      '--nonrotational', $(if ($hdd) { 'off' } else { 'on' }), '--discard', $(if ($hdd) { 'off' } else { 'on' })) -NoThrow
  } else { Step "  the VM is running: its size and disk settings apply after it is stopped and this is run again" }
  if ("$state" -notmatch 'running') { Run $vbox @('startvm', $Name, '--type', 'headless') }
  $start = "startvm $Name --type headless"
  $exe = $vbox
  $mac = ((& $vbox showvminfo $Name --machinereadable) -match '^macaddress1=') -replace '^macaddress1="?|"$', ''
} else {
  $vmx = Join-Path $Dir 'pentaframe.vmx'
  $c = Get-Content $vmx | Where-Object { $_ -notmatch '^(memsize|numvcpus|guestinfo\.pf_token|serial0\.\w+|usb\.present|ehci\.present|usb_xhci\.present) =' }
  $c += 'usb.present = "TRUE"'; $c += 'ehci.present = "TRUE"'; $c += 'usb_xhci.present = "TRUE"' 
  $c += "memsize = `"$mem`""; $c += "numvcpus = `"$cpus`""; $c += "guestinfo.pf_token = `"$token`""
  $c += 'serial0.present = "TRUE"'; $c += 'serial0.fileType = "file"'; $c += "serial0.fileName = `"$(Join-Path $LogDir 'vm-console.log')`""
  Set-Content -Path $vmx -Value $c -Encoding ascii
  Step "  wrote $vmx (token hidden)"
  $type = if ($vmrun -match 'Player') { 'player' } else { 'ws' }
  # Running again: a soft stop first, so the VM updates itself at start.
  Run $vmrun @('-T', $type, 'stop', $vmx, 'soft') -NoThrow
  if ($wantGb -gt 0) {
    $vdm = Join-Path (Split-Path $vmrun) 'vmware-vdiskmanager.exe'
    if (Test-Path $vdm) { Run $vdm @('-x', "${wantGb}GB", $vmdk) -NoThrow; Step "  disk grown to $wantGb GB (if it was smaller): the farm takes the new space at its start" }
    else { Step "  vmware-vdiskmanager.exe not found next to vmrun: grow the disk in VMware (VM settings -> Hard Disk -> Expand) to $wantGb GB" }
  }
  Run $vmrun @('-T', $type, 'start', $vmx, 'nogui')
  $start = "-T $type start `"$vmx`" nogui"
  $exe = $vmrun
  $mac = ''
}
Step "  VM console output (its boot and first setup) is logged to $(Join-Path $LogDir 'vm-console.log')"

Step '6/6 start with Windows, wait for the farm'
# Start the VM with Windows, visibly: a shortcut in your Startup folder (Task Manager -> Startup
# lists it as "PENTAFRAME VM", where it can be switched off). Older installers used a hidden
# scheduled task: removed.
try { if (Get-ScheduledTask -TaskName 'PENTAFRAME VM' -ErrorAction SilentlyContinue) { Unregister-ScheduledTask -TaskName 'PENTAFRAME VM' -Confirm:$false; Step '  removed the old scheduled task' } } catch { Step "  old scheduled task not removed: $($_.Exception.Message)" }
$ws = New-Object -ComObject WScript.Shell
$startup = [Environment]::GetFolderPath('Startup')
$lnk = $ws.CreateShortcut((Join-Path $startup 'PENTAFRAME VM.lnk'))
$lnk.TargetPath = $exe; $lnk.Arguments = $start; $lnk.WindowStyle = 7; $lnk.Description = 'Starts the PENTAFRAME farm VM (see VirtualBox)'; $lnk.Save()
Step "  starts at logon: $(Join-Path $startup 'PENTAFRAME VM.lnk')  (Task Manager -> Startup to switch it off)"
# Shortcuts in the Start menu: the panel, the VM folder with its logs.
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'PENTAFRAME'
New-Item -ItemType Directory -Force -Path $menu | Out-Null
Set-Content -Path (Join-Path $menu 'PENTAFRAME panel.url') -Value "[InternetShortcut]`r`nURL=https://pentaframe.local:7700/`r`n" -Encoding ascii
$l2 = $ws.CreateShortcut((Join-Path $menu 'PENTAFRAME folder and logs.lnk')); $l2.TargetPath = $Dir; $l2.Save()
# Switched off from inside (shutdown, /sleep): this starts it again without opening VirtualBox.
$l3 = $ws.CreateShortcut((Join-Path $menu 'Start the farm.lnk')); $l3.TargetPath = $exe; $l3.Arguments = $start; $l3.WindowStyle = 7; $l3.Description = 'Starts the PENTAFRAME farm VM'; $l3.Save()
Step "  Start menu: PENTAFRAME (panel, Start the farm, folder and logs)"
# A farm must not sleep on mains power.
Run 'powercfg' @('/change', 'standby-timeout-ac', '0') -NoThrow

Step 'the VM is setting itself up (first start: 5-15 minutes, it downloads cluster images)...'
$url = 'https://pentaframe.local:7700/'
function Find-VmIp {
  if (-not $mac) { return $null }
  $m = ($mac -replace '(..)(?!$)', '$1-').ToUpper()
  (Get-NetNeighbor -AddressFamily IPv4 -ErrorAction SilentlyContinue | Where-Object { $_.LinkLayerAddress -eq $m } | Select-Object -First 1).IPAddress
}
$ok = $false; $vmIp = $null; $last = ''
for ($i = 0; $i -lt 180; $i++) {
  & curl.exe -sk -o NUL -m 5 "${url}healthz" 2>$null
  if ($LASTEXITCODE -eq 0) { $ok = $true; break }
  if (-not $vmIp) { $vmIp = Find-VmIp; if ($vmIp) { Step "  the VM has address $vmIp (MAC $mac)" } }
  if (-not $vmIp -and (Test-Path (Join-Path $LogDir 'vm-console.log'))) {
    # The VM prints its address on its screen (logged): "... at 192.168.1.102" / "panel https://192.168.1.102:7700/".
    $hit = Select-String -Path (Join-Path $LogDir 'vm-console.log') -Pattern "control node at (\d+\.\d+\.\d+\.\d+)|panel https://(\d+\.\d+\.\d+\.\d+):7700" -ErrorAction SilentlyContinue | Select-Object -Last 1
    if ($hit) { $g = $hit.Matches[0].Groups; $vmIp = if ($g[1].Success) { $g[1].Value } else { $g[2].Value }; Step "  the VM has address $vmIp (from its screen)" }
  }
  if ($vmIp) {
    & curl.exe -sk -o NUL -m 5 "https://${vmIp}:7700/healthz" 2>$null
    if ($LASTEXITCODE -eq 0) { $ok = $true; $url = "https://${vmIp}:7700/"; Step '  the panel answers by IP; the name pentaframe.local does not resolve on this computer'; break }
  }
  $cons = Join-Path $LogDir 'vm-console.log'
  if ($i % 12 -eq 0) {
    $tail = if (Test-Path $cons) { (Get-Content $cons -Tail 1 -ErrorAction SilentlyContinue) -replace '\x1b\[[0-9;]*[A-Za-z]', '' } else { '' }
    $msg = "  waiting... $([int]($i * 5 / 60)) min" + $(if ($tail -and $tail -ne $last) { " | VM: $tail" } else { '' })
    $last = $tail; Step $msg
  }
  Start-Sleep -Seconds 5
}
# The farm's certificate into this user's trusted certificates: the panel then opens without
# the red warning in Chrome and Edge. Windows asks to confirm. PF_NO_CA=1 skips it.
if ($ok -and -not $env:PF_NO_CA) {
  $ca = Join-Path $env:TEMP 'pentaframe-ca.crt'
  & curl.exe -sk -o $ca -m 10 "${url}ca.crt" 2>$null
  if ($LASTEXITCODE -eq 0 -and (Test-Path $ca) -and ((Get-Content $ca -Raw) -match 'BEGIN CERTIFICATE')) {
    Step "  installing the farm's certificate so the panel opens without a warning (Windows asks: answer Yes)"
    try {
      Import-Certificate -FilePath $ca -CertStoreLocation Cert:\CurrentUser\Root -ErrorAction Stop | Out-Null
      Step '  certificate installed: restart the browser (Firefox: see Access in the panel)'
    } catch { Step "  certificate not installed ($($_.Exception.Message)); the panel's Access page has it" }
  }
}
Write-Host ''
if ($ok) { Step "PENTAFRAME farm is ready: $url" } else {
  Step 'Still starting. In a few minutes open https://pentaframe.local:7700/'
  if ($vmIp) { Step "  or by address: https://${vmIp}:7700/" }
  Step '(if that does not open: the VM runs without a window; open VirtualBox or VMware, select PENTAFRAME and choose Show: its screen prints the address. Or look for "pentaframe" in your router).'
}
Step "  Admin token: $token   (also in $tokenFile)"
Step '  Other computers join with the command in the panel (Farm settings); this one already lends the farm its VM.'
} catch {
  Step "FAILED: $($_.Exception.Message)"
  Step "  at: $($_.InvocationInfo.PositionMessage -replace "`r?`n", ' ')"
  Step "Send this log when asking for help: $Log"
  throw
} finally {
  Step "log saved: $Log"
  try { Stop-Transcript | Out-Null } catch { }
}
