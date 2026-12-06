#!/bin/sh
# PENTAFRAME plugin for macOS and FreeBSD: the computer joins the farm as a host.
# Its role (none / worker / control) is chosen in the panel; for a role the
# farm runs a small Debian VM here (Lima on macOS, bhyve on FreeBSD) that
# joins as an ordinary node.
#
#   curl -sfL http://10.77.0.1:8080/install-host.sh | sudo sh
#
# Needs a wired connection to the farm switch. Remove: see the end.
set -eu
SERVER="${SERVER:-@SERVER@}"
REGISTRY="${REGISTRY:-@REGISTRY@}"
BASE="http://$SERVER:8080"
[ "$(id -u)" = 0 ] || { echo "run as root (sudo)"; exit 1; }
OS=$(uname -s)
ARCH=$(uname -m); [ "$ARCH" = arm64 ] && ARCH=aarch64; [ "$ARCH" = amd64 ] && ARCH=x86_64
IFACE=$(route -n get default 2>/dev/null | awk '/interface:/{print $2}')
echo "PENTAFRAME: connecting $(hostname) ($OS $ARCH) to the farm at $REGISTRY"

fetch() { curl -sfL "$BASE/$1" -o "$2"; }

case "$OS" in
Darwin)
  ETC="/Library/Application Support/Pentaframe"; BIN=/usr/local/libexec/pentaframe
  mkdir -p "$ETC" "$BIN"; chmod 700 "$ETC"
  fetch "bin/pf-agent-macos-$ARCH" "$BIN/pf-agent"; chmod 755 "$BIN/pf-agent"
  fetch ca.crt "$ETC/ca.crt"
  # Lima never runs as root: it runs as the person sitting at this Mac.
  VMUSER="${SUDO_USER:-$(stat -f %Su /dev/console)}"
  [ -n "$VMUSER" ] && [ "$VMUSER" != root ] || { echo "run with sudo from your own account"; exit 1; }
  BREW=$(ls /opt/homebrew/bin/brew /usr/local/bin/brew 2>/dev/null | head -1 || true)
  [ -n "$BREW" ] || { echo "install Homebrew first: https://brew.sh"; exit 1; }
  sudo -u "$VMUSER" -H "$BREW" install lima socket_vmnet
  # socket_vmnet gives the VM its own address on the farm network (bridged).
  # Lima only trusts a root-owned copy outside Homebrew.
  mkdir -p /opt/socket_vmnet/bin
  install -m 755 "$(sudo -u "$VMUSER" -H "$BREW" --prefix)/opt/socket_vmnet/bin/socket_vmnet" /opt/socket_vmnet/bin/socket_vmnet
  NETS="$(eval echo ~"$VMUSER")/.lima/_config/networks.yaml"
  if [ ! -f "$NETS" ]; then
    sudo -u "$VMUSER" mkdir -p "$(dirname "$NETS")"
    sudo -u "$VMUSER" tee "$NETS" >/dev/null <<YAML
# Written by the PENTAFRAME plugin: the farm VM is bridged to $IFACE.
paths:
  socketVMNet: /opt/socket_vmnet/bin/socket_vmnet
group: everyone
networks:
  bridged:
    mode: bridged
    interface: $IFACE
YAML
  else
    echo "note: keeping your $NETS; the 'bridged' network must use $IFACE"
  fi
  LIMACTL=$(dirname "$BREW")/limactl
  sudo -u "$VMUSER" -H "$LIMACTL" sudoers > /etc/sudoers.d/lima
  chmod 440 /etc/sudoers.d/lima
  PLIST=/Library/LaunchDaemons/io.pentaframe.agent.plist
  cat > "$PLIST" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>io.pentaframe.agent</string>
  <key>ProgramArguments</key><array>
    <string>$BIN/pf-agent</string><string>--registry</string><string>$REGISTRY</string>
    <string>--log-file</string><string>/Library/Logs/pentaframe-agent.log</string>
  </array>
  <key>EnvironmentVariables</key><dict>
    <key>PF_VM_USER</key><string>$VMUSER</string>
    <key>PF_ALLOW_COMMANDS</key><string>${PF_ALLOW_COMMANDS:-}</string>
    <key>PATH</key><string>$(dirname "$BREW"):/usr/bin:/bin:/usr/sbin:/sbin</string>
  </dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
</dict></plist>
PLIST
  launchctl bootout system "$PLIST" 2>/dev/null || true
  launchctl bootstrap system "$PLIST"
  CODE=$("$BIN/pf-agent" --pairing-code)
  FP=$(shasum -a 256 "$ETC/ca.crt" | cut -c1-16)
  echo "tip: a sleeping Mac freezes the farm VM; on mains power: sudo pmset -c sleep 0"
  UNINSTALL="sudo launchctl bootout system $PLIST; sudo rm -rf $PLIST $BIN '$ETC'"
  LOG=/Library/Logs/pentaframe-agent.log
  ;;
FreeBSD)
  ETC=/usr/local/etc/pentaframe
  mkdir -p "$ETC" /var/db/pentaframe; chmod 700 /var/db/pentaframe
  fetch "bin/pf-agent-freebsd-$ARCH" /usr/local/sbin/pf-agent; chmod 755 /usr/local/sbin/pf-agent
  fetch ca.crt "$ETC/ca.crt"
  pkg install -y vm-bhyve bhyve-firmware
  if [ -z "$(sysrc -n vm_dir 2>/dev/null || true)" ]; then
    if zfs list zroot >/dev/null 2>&1; then
      zfs create -p zroot/vm; sysrc vm_dir="zfs:zroot/vm"
    else
      mkdir -p /vm; sysrc vm_dir=/vm
    fi
  fi
  sysrc vm_enable=YES
  vm init
  # The VM gets its own address on the farm network: bridged to $IFACE.
  vm switch list | grep -q '^public ' || { vm switch create public; vm switch add public "$IFACE"; }
  cat > /usr/local/etc/rc.d/pf_agent <<'RC'
#!/bin/sh
# PROVIDE: pf_agent
# REQUIRE: NETWORKING vm
# KEYWORD: shutdown
. /etc/rc.subr
name=pf_agent
rcvar=pf_agent_enable
load_rc_config $name
: ${pf_agent_enable:=NO}
pidfile=/var/run/pf_agent.pid
command=/usr/sbin/daemon
command_args="-r -P ${pidfile} -o /var/log/pentaframe-agent.log /usr/local/sbin/pf-agent --registry ${pf_agent_registry}"
run_rc_command "$1"
RC
  chmod 755 /usr/local/etc/rc.d/pf_agent
  sysrc pf_agent_enable=YES pf_agent_registry="$REGISTRY"
  service pf_agent restart
  CODE=$(/usr/local/sbin/pf-agent --pairing-code)
  FP=$(sha256 -q "$ETC/ca.crt" | cut -c1-16)
  UNINSTALL="service pf_agent stop; sysrc -x pf_agent_enable pf_agent_registry; rm -rf /usr/local/etc/rc.d/pf_agent /usr/local/sbin/pf-agent $ETC /var/db/pentaframe"
  LOG=/var/log/pentaframe-agent.log
  ;;
*)
  echo "unsupported OS $OS: Linux computers use install-node.sh, Windows install-host.ps1"; exit 1 ;;
esac

echo "farm CA fingerprint: $FP (compare with the panel, Settings)"
echo "done: the computer appears in the panel in a minute (pairing code $CODE)."
echo "Choose its role there: Worker or Control. Log: $LOG"
echo "To leave the farm: Retire it in the panel (the VM is deleted), then: $UNINSTALL"
