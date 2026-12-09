#!/bin/sh
# Turns this Debian machine into the FIRST control node of a PENTAFRAME farm.
# Run once as root on the control node (e.g. the ThinkCentre M600).
# Needs in /usr/local/bin: k3s, pf-registry, pf-agent. Units from deploy/ in /etc/systemd/system.
#
#   sh bootstrap-control.sh 192.168.1.10                    # one control node
#   sh bootstrap-control.sh 192.168.1.10 192.168.1.250 enp1s0  # + floating virtual IP (kube-vip)
#
# The virtual IP must be a free address outside the router's DHCP range. It always
# lives on a healthy control node: point nodes and the panel at it, and the farm
# keeps working when any single control node goes down.
set -eu
IP="${1:?usage: bootstrap-control.sh <this machine's LAN IP> [virtual IP] [interface]}"
VIP="${2:-}"
IFACE="${3:-$(ip -4 route show default | awk '{print $5; exit}')}"
ENTRY="${VIP:-$IP}"
NAME="$(hostname)"
KUBE_VIP_IMAGE="${KUBE_VIP_IMAGE:-ghcr.io/kube-vip/kube-vip:v0.8.9}"

# 1. k3s server, starting a new cluster with embedded etcd (so more control nodes can join later)
mkdir -p /etc/rancher/k3s
# PF_DATASTORE=sqlite (the ready VM): one file instead of etcd, far fewer disk writes.
# It turns into etcd by itself when a second control node is added (cluster-init then).
if [ "${PF_DATASTORE:-etcd}" = sqlite ]; then INIT=""; else INIT="cluster-init: true"; fi
cat > /etc/rancher/k3s/config.yaml <<CFG
$INIT
node-name: "$NAME"
# Container logs: rotated small, so a busy app does not wear the disk out.
kubelet-arg:
  - "container-log-max-size=10Mi"
  - "container-log-max-files=2"
  # Unused program images are cleared earlier, so a small disk keeps room for new apps.
  - "image-gc-high-threshold=75"
  - "image-gc-low-threshold=60"
# Pod traffic between nodes goes through WireGuard: encrypted on the wire.
flannel-backend: wireguard-native
secrets-encryption: true
node-label:
  - "pf/control=true"
CFG
if [ -n "$VIP" ]; then printf 'tls-san:\n  - "%s"\n' "$VIP" >> /etc/rancher/k3s/config.yaml; fi
chmod 600 /etc/rancher/k3s/config.yaml
systemctl daemon-reload
systemctl enable --now k3s.service
echo "waiting for k3s..."
until k3s kubectl get --raw /readyz >/dev/null 2>&1; do sleep 3; done

# 1b. floating virtual IP for the control plane and the registry
if [ -n "$VIP" ]; then
  M=/var/lib/rancher/k3s/server/manifests
  curl -sfL https://kube-vip.io/manifests/rbac.yaml > "$M/kube-vip-rbac.yaml"
  k3s ctr image pull "$KUBE_VIP_IMAGE" >/dev/null
  k3s ctr run --rm --net-host "$KUBE_VIP_IMAGE" pf-kube-vip /kube-vip manifest daemonset \
    --interface "$IFACE" --address "$VIP" --inCluster --taint --controlplane --arp --leaderElection > "$M/kube-vip.yaml"
  echo "virtual IP $VIP on $IFACE"
fi

# 2. registry config (only if there is none yet)
mkdir -p /etc/pf
if [ ! -f /etc/pf/registry.toml ]; then
  # PF_ADMIN_TOKEN: given by the VM installer (a ready farm VM), otherwise new.
  TOKEN="${PF_ADMIN_TOKEN:-$(head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n')}"
  cat > /etc/pf/registry.toml <<CFG
listen = "0.0.0.0:7700"
db_path = "/var/lib/pf-registry/registry.db"
# trusted: plug and play, every machine on the farm network joins by itself.
# Keep the farm on its own switch/VLAN. strict: approve each node with its code.
approval = "trusted"
admin_token = "$TOKEN"
# A fresh farm starts with the core and the apps; Options → Modules switches the rest on.
first_modules = "simple"
heartbeat_secs = 30
hostname_prefix = "pf"

[k3s]
server_url = "https://$ENTRY:6443"
token_file = "/var/lib/rancher/k3s/server/node-token"

[orchestrator]
kubectl = ["k3s", "kubectl"]

[ha]
enabled = true
lease_secs = 15

[tls]
ca_cert = "/etc/pf/ca.crt"
ca_key = "/etc/pf/ca.key"
extra_sans = [${VIP:+"$VIP"}]
CFG
  chmod 600 /etc/pf/registry.toml
  echo "admin token for the panel: $TOKEN"
  # second factor for the panel: 6-digit code from a phone authenticator
  if [ "${PF_NO_TOTP:-0}" = 1 ]; then
    echo "two-factor login is off for now (turn it on: pf-registry --config /etc/pf/registry.toml --init-totp)"
  else
  /usr/local/bin/pf-registry --config /etc/pf/registry.toml --init-totp > /tmp/pf-totp.txt
  SEC="$(grep totp_secret /tmp/pf-totp.txt | cut -d'"' -f2)"
  printf '\n[admin]\ntotp_secret = "%s"\n' "$SEC" >> /etc/pf/registry.toml
  echo "add to your authenticator app:"; grep otpauth /tmp/pf-totp.txt; rm -f /tmp/pf-totp.txt
  fi
fi
# the farm CA: ca.crt goes into node images, ca.key never leaves control nodes
[ -f /etc/pf/ca.crt ] || /usr/local/bin/pf-registry --config /etc/pf/registry.toml --init-ca
printf 'PF_REGISTRY_ID=%s\nPF_ADVERTISE_URL=https://%s:7700\n' "$NAME" "$IP" > /etc/default/pf-registry
systemctl enable --now pf-registry.service

# 3. the agent on this machine too, marked as the existing control node
mkdir -p /etc/systemd/system/pf-agent.service.d
cat > /etc/systemd/system/pf-agent.service.d/bootstrap.conf <<CFG
[Service]
# 127.0.0.1 first: the registry is on this same computer, and a laptop that moves to
# another network loses the address it had at install.
Environment=PF_REGISTRY=https://127.0.0.1:7700,https://$IP:7700
ExecStart=
ExecStart=/usr/local/bin/pf-agent --bootstrap-control
CFG
systemctl daemon-reload
systemctl enable --now pf-agent.service

# pf: the farm console in a terminal (pf /help, pf df -h, pf @pc1 …).
PFCLI="$(dirname "$0")/../pxe/overlay/usr/local/bin/pf"
[ -f "$PFCLI" ] && install -m 755 "$PFCLI" /usr/local/bin/pf

echo "done: open https://$ENTRY:7700/"
echo "in a terminal: pf /help  (the same console as the panel and the bot)"
echo "network boot for the other machines: sudo sh pxe/setup-pxe.sh SERVER=$IP NETWORK=<your network, e.g. 192.168.1.0> REGISTRY=https://$ENTRY:7700"
echo "(the browser warns about the farm CA: install /etc/pf/ca.crt on your devices to remove the warning)"
