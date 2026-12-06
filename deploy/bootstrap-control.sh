#!/bin/sh
# Turns this Debian machine into the FIRST control node of a PENTAFRAME farm.
# Run once as root on the control node (e.g. the ThinkCentre M600).
# Needs in /usr/local/bin: k3s, pf-registry, pf-agent. Units from deploy/ in /etc/systemd/system.
#
#   sh bootstrap-control.sh 192.168.1.10
#
set -eu
IP="${1:?usage: bootstrap-control.sh <this machine's LAN IP>}"
NAME="$(hostname)"

# 1. k3s server, starting a new cluster with embedded etcd (so more control nodes can join later)
mkdir -p /etc/rancher/k3s
cat > /etc/rancher/k3s/config.yaml <<CFG
cluster-init: true
node-name: "$NAME"
node-label:
  - "pf/control=true"
CFG
chmod 600 /etc/rancher/k3s/config.yaml
systemctl daemon-reload
systemctl enable --now k3s.service
echo "waiting for k3s..."
until k3s kubectl get --raw /readyz >/dev/null 2>&1; do sleep 3; done

# 2. registry config (only if there is none yet)
mkdir -p /etc/pf
if [ ! -f /etc/pf/registry.toml ]; then
  TOKEN="$(head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n')"
  cat > /etc/pf/registry.toml <<CFG
listen = "0.0.0.0:7700"
db_path = "/var/lib/pf-registry/registry.db"
approval = "strict"
admin_token = "$TOKEN"
heartbeat_secs = 30
hostname_prefix = "pf"

[k3s]
server_url = "https://$IP:6443"
token_file = "/var/lib/rancher/k3s/server/node-token"

[orchestrator]
kubectl = ["k3s", "kubectl"]

[ha]
enabled = true
lease_secs = 15
CFG
  chmod 600 /etc/pf/registry.toml
  echo "admin token for the panel: $TOKEN"
fi
printf 'PF_REGISTRY_ID=%s\nPF_ADVERTISE_URL=http://%s:7700\n' "$NAME" "$IP" > /etc/default/pf-registry
systemctl enable --now pf-registry.service

# 3. the agent on this machine too, marked as the existing control node
mkdir -p /etc/systemd/system/pf-agent.service.d
cat > /etc/systemd/system/pf-agent.service.d/bootstrap.conf <<CFG
[Service]
Environment=PF_REGISTRY=http://$IP:7700
ExecStart=
ExecStart=/usr/local/bin/pf-agent --bootstrap-control
CFG
systemctl daemon-reload
systemctl enable --now pf-agent.service

echo "done: open http://$IP:7700/ and approve this machine in the panel"
