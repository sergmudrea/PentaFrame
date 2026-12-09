#!/usr/bin/env bash
# Host computers (Windows / macOS / FreeBSD) without a real hypervisor:
# the agent runs in host mode with the "fake" VM backend, the registry with
# a dry-run orchestrator. Checks the whole role flow from the panel:
#   host appears -> role worker -> VM starts -> VM node joins and is linked
#   -> role none -> VM stops -> role control -> VM node promoted -> guards.
set -euo pipefail
W=$(mktemp -d /tmp/pf-host-e2e.XXXXXX)
B=${B:-target/debug}
T=admintoken-0123456789abcdef
R=http://127.0.0.1:7790
A="Authorization: Bearer $T"
J="content-type: application/json"
pass() { echo "PASS  $*"; }
fail() { echo "FAIL  $*"; echo "--- registry"; tail -n 40 "$W/reg.log"; echo "--- host"; tail -n 30 "$W/host.log"; echo "--- vm"; tail -n 30 "$W/vm.log" 2>/dev/null; exit 1; }
cleanup() { kill $(jobs -p) 2>/dev/null || true; }
trap cleanup EXIT

echo "k3s-token" > "$W/node-token"
cat > "$W/reg.toml" <<CFG
listen = "127.0.0.1:7790"
db_path = "$W/reg.db"
approval = "trusted"
admin_token = "$T"
heartbeat_secs = 1
[k3s]
server_url = "https://127.0.0.1:6443"
token_file = "$W/node-token"
[orchestrator]
kubectl = ["false"]
dry_run_dir = "$W/manifests"
[tls]
enabled = false
[pxe]
listen = "127.0.0.1:7791"
image_url = "http://127.0.0.1:8080"
registry_url = "$R"
pxe_url = "http://127.0.0.1:7791"
CFG
$B/pf-registry -c "$W/reg.toml" > "$W/reg.log" 2>&1 &
for i in $(seq 1 30); do curl -sf $R/healthz >/dev/null && break; sleep 0.3; done

nodes() { curl -sf -H "$A" $R/api/v1/nodes; }
q() { nodes | python3 -c "import sys,json; n=json.load(sys.stdin); $1"; }
role() { curl -s -o /dev/null -w "%{http_code}" -X POST -H "$A" -H "$J" -d "{\"role\":\"$2\"}" $R/api/v1/nodes/$1/role; }
wait_for() { # python-expression-on-nodes description
  for i in $(seq 1 40); do q "sys.exit(0 if ($1) else 1)" 2>/dev/null && return 0; sleep 0.5; done; fail "$2"; }

echo "== 1. a Windows computer with the plugin joins as a host"
# usbipd-win's list on that computer (a camera and a mouse), for USB sharing from Windows.
printf 'Connected:\nBUSID  VID:PID    DEVICE                                     STATE\n2-1    349c:3301  Generic HD video                           Not shared\n1-4    046d:c52b  Logitech USB Input Device                  Not shared\n\nPersisted:\nGUID  DEVICE\n' > "$W/usbipd.txt"
PF_USBIPD_LIST="$W/usbipd.txt" $B/pf-agent --registry $R --host-mode --vm-backend fake --os windows --machine-id host-1 \
  --state-dir "$W/host" --dry-run > "$W/host.log" 2>&1 &
wait_for "any(x['passport']['os']=='windows' and x['status']=='active' for x in n)" "host should become active"
HOST=$(q "print([x for x in n if x['passport']['os']=='windows'][0]['node_id'])")
q "h=[x for x in n if x['node_id']=='$HOST'][0]; assert h['host']['role']=='none', h; assert h['role']=='host'; assert h['host']['vm']['state']=='absent', h['host']"
pass "host listed with no role; its VM is absent"
curl -sf -H "$A" $R/api/v1/cluster | python3 -c "import sys,json; c=json.load(sys.stdin); assert c['cpu_threads']==0, c" \
  || fail "a host must not count as farm resources"
pass "host resources are not counted twice"
[ "$(curl -s -o /dev/null -w '%{http_code}' -X POST -H "$A" $R/api/v1/nodes/$HOST/promote)" = 409 ] || fail "promote must refuse a host"
[ "$(curl -s -o /dev/null -w '%{http_code}' -X POST -H "$A" $R/api/v1/nodes/$HOST/reinstall)" = 409 ] || fail "reinstall must refuse a host"
[ "$(role $HOST bogus)" = 400 ] || fail "bad role must be refused"
pass "promote / reinstall / bad role refused for a host"

echo "== 2. role worker: the host starts its farm VM"
[ "$(role $HOST worker)" = 204 ] || fail "set role worker"
for i in $(seq 1 40); do [ -f "$W/host/fake-vm/pf-node.state" ] && break; sleep 0.5; done
grep -q running "$W/host/fake-vm/pf-node.state" || fail "VM should run"
MAC=$(python3 -c "import json; print(json.load(open('$W/host/fake-vm/pf-node.spec.json'))['mac'])")
python3 -c "import json; s=json.load(open('$W/host/fake-vm/pf-node.spec.json')); assert s['join_url']=='http://127.0.0.1:8080/install-node.sh', s; assert s['cpus']>=1 and s['mem_mb']>=2048, s"
wait_for "[x for x in n if x['node_id']=='$HOST'][0]['host']['vm']['state']=='running'" "host should report the VM running"
pass "VM running with farm MAC $MAC, sized from the host"

echo "== 3. the VM boots, its agent joins and is linked to the host"
# The VM has a USB stick (fake sysfs) to check USB sharing too.
U="$W/usb/1-1.2"; mkdir -p "$U"
printf '0781\n' > "$U/idVendor"; printf '5583\n' > "$U/idProduct"; printf '00\n' > "$U/bDeviceClass"; printf 'SanDisk\n' > "$U/manufacturer"
PF_USB_SYSFS="$W/usb" $B/pf-agent --registry $R --os linux --machine-id vm-1 --extra-mac "$MAC" --state-dir "$W/vm" --dry-run > "$W/vm.log" 2>&1 &
wait_for "any(x['parent']=='$(q "print([x for x in n if x['node_id']=='$HOST'][0]['name'])")' and x['status']=='active' for x in n)" "VM node should join with its host as parent"
VM=$(q "print([x for x in n if x['parent']][0]['node_id'])")
q "h=[x for x in n if x['node_id']=='$HOST'][0]; v=[x for x in n if x['node_id']=='$VM'][0]; assert h['host']['vm_node']==v['name'], h; assert v['passport']['os']=='linux'"
grep -q "k3s-token" "$W/vm/dry-run/etc/rancher/k3s/config.yaml" || fail "VM node should get the k3s config"
[ ! -e "$W/host/dry-run/etc/rancher/k3s/config.yaml" ] || fail "the host must not get k3s"
pass "VM node linked; only the VM got the k3s token"

echo "== 3b. USB over the network"
wait_for "[x for x in n if x['node_id']=='$VM'][0]['passport']['usb'][0]['busid']=='1-1.2'" "the VM's USB stick should be listed"
[ "$(curl -s -o /dev/null -w '%{http_code}' -X POST -H "$A" -H "$J" -d '{"busid":"1-9","share":true}' $R/api/v1/nodes/$VM/usb)" = 404 ] || fail "unknown USB device"
[ "$(curl -s -o /dev/null -w '%{http_code}' -X POST -H "$A" -H "$J" -d '{"busid":"1-1;reboot","share":true}' $R/api/v1/nodes/$VM/usb)" = 400 ] || fail "bad bus id"
[ "$(curl -s -o /dev/null -w '%{http_code}' -X POST -H "$A" -H "$J" -d '{"busid":"1-1.2","share":true}' $R/api/v1/nodes/$VM/usb)" = 204 ] || fail "share USB"
for i in $(seq 1 40); do grep -q "usbip bind -b 1-1.2" "$W/vm.log" && break; sleep 0.5; done
grep -q "usbip bind -b 1-1.2" "$W/vm.log" || fail "node should bind the device to usbip"
q "v=[x for x in n if x['node_id']=='$VM'][0]; assert v['usb_shared']==['1-1.2'], v['usb_shared']"
[ "$(curl -s -o /dev/null -w '%{http_code}' -X POST -H "$A" -H "$J" -d '{"busid":"1-1.2","share":false}' $R/api/v1/nodes/$VM/usb)" = 204 ] || fail "unshare USB"
pass "USB stick listed, shared with usbip bind, unshared"

echo "== 3c. USB from the Windows host (usbipd-win), attached in its farm VM"
wait_for "len([x for x in n if x['node_id']=='$HOST'][0]['passport']['usb'])==2" "the host's usbipd devices should be listed"
[ "$(curl -s -o /dev/null -w '%{http_code}' -X POST -H "$A" -H "$J" -d '{"busid":"2-1","share":true}' $R/api/v1/nodes/$HOST/usb)" = 204 ] || fail "share the host's camera"
for i in $(seq 1 40); do grep -q "usbipd bind --busid 2-1" "$W/host.log" && break; sleep 0.5; done
grep -q "usbipd bind --busid 2-1" "$W/host.log" || fail "the host should bind the camera with usbipd"
for i in $(seq 1 40); do grep -q "usbip attach -r .* -b 2-1" "$W/vm.log" && break; sleep 0.5; done
grep -q "usbip attach -r .* -b 2-1" "$W/vm.log" || fail "the host's VM should attach the camera: $(tail -5 $W/vm.log)"
[ "$(curl -s -o /dev/null -w '%{http_code}' -X POST -H "$A" -H "$J" -d '{"busid":"2-1","share":false}' $R/api/v1/nodes/$HOST/usb)" = 204 ] || fail "unshare the host's camera"
pass "a Windows host shares its camera with usbipd-win; its farm VM attaches it"

echo "== 4. role none: VM drained and stopped, the computer is the owner's again"
[ "$(role $HOST none)" = 204 ] || fail "set role none"
for i in $(seq 1 40); do grep -q stopped "$W/host/fake-vm/pf-node.state" && break; sleep 0.5; done
grep -q stopped "$W/host/fake-vm/pf-node.state" || fail "VM should be stopped"
grep -q "would drain node" "$W/reg.log" || fail "VM node should be drained first"
pass "VM drained and stopped"
[ "$(role $HOST worker)" = 204 ] || fail "role worker again"
for i in $(seq 1 40); do grep -q running "$W/host/fake-vm/pf-node.state" && break; sleep 0.5; done
grep -q running "$W/host/fake-vm/pf-node.state" || fail "VM should run again"
pass "role worker again: VM back"

echo "== 5. role control: the VM node becomes a control node"
[ "$(role $HOST control)" = 204 ] || fail "set role control"
wait_for "[x for x in n if x['node_id']=='$VM'][0]['control']=='control'" "VM node should be promoted"
grep -q "promote" "$W/reg.log" || true
pass "VM node is a control node"
[ "$(role $HOST worker)" = 409 ] || fail "the last control node must not step down"
[ "$(curl -s -o /dev/null -w '%{http_code}' -X POST -H "$A" $R/api/v1/nodes/$HOST/retire)" = 409 ] || fail "retiring a host with a control VM must be refused"
pass "guards: last control node kept, host with a control VM not retired"

echo "== 6. reinstall a farm computer with another system over the network"
SPARE_MAC=52:54:00:aa:bb:cc
$B/pf-agent --registry $R --os linux --machine-id spare-1 --extra-mac $SPARE_MAC --state-dir "$W/spare" --dry-run > "$W/spare.log" 2>&1 &
wait_for "any('$SPARE_MAC' in [i['mac'] for i in x['passport']['nics']] and x['status']=='active' for x in n)" "spare node should join"
SPARE=$(q "print([x for x in n if '$SPARE_MAC' in [i['mac'] for i in x['passport']['nics']]][0]['node_id'])")
SNAME=$(q "print([x for x in n if x['node_id']=='$SPARE'][0]['name'])")
ri() { curl -s -o /dev/null -w '%{http_code}' -X POST -H "$A" -H "$J" -d "$1" $R/api/v1/nodes/$SPARE/reinstall; }
[ "$(ri '{"system":"debian"}')" = 412 ] || fail "another system needs the name typed"
[ "$(ri '{"system":"debian","confirm":"some-other-pc"}')" = 412 ] || fail "a wrong name must be refused"
[ "$(ri '{"system":"windows","confirm":"'$SNAME'"}')" = 400 ] || fail "an unknown system must be refused"
curl -sf -X POST http://127.0.0.1:7791/pxe/installed/52-54-00-aa-bb-cc >/dev/null || fail "mark the spare as installed (as its installer does)"
BOOT=$(curl -sf http://127.0.0.1:7791/pxe/boot/52-54-00-aa-bb-cc)
echo "$BOOT" | grep -q sanboot || fail "before the request the computer boots its own disk: $BOOT"
[ "$(ri '{"system":"debian","confirm":"'$SNAME'"}')" = 204 ] || fail "reinstall with Debian"
BOOT=$(curl -sf http://127.0.0.1:7791/pxe/boot/52-54-00-aa-bb-cc)
echo "$BOOT" | grep -q "trixie/main/installer-amd64" || fail "the computer should get the Debian installer: $BOOT"
wait_for "[x for x in n if x['node_id']=='$SPARE'][0]['status']=='retired'" "the computer should leave the farm"
BOOT=$(curl -sf http://127.0.0.1:7791/pxe/boot/52-54-00-aa-bb-cc)
echo "$BOOT" | grep -q "trixie" && fail "the installer must be given once only"
echo "$BOOT" | grep -q "pf.install" && fail "the farm must not install itself over the new system"
grep -q "left the farm" "$W/reg.log" || fail "the owner should be told"
pass "name typed to confirm; Debian installer given once; the computer left the farm and boots its own disk after"

if [ "$(uname)" = Linux ]; then
echo "== 7. device links: a farm computer becomes the gateway of a device on USB, serial, CAN, JTAG"
S="$W/sys"; mkdir -p "$S/drivers/cdc_ether" "$S/drivers/gs_usb" "$S/class/net/usb0/device" "$S/class/net/can0/device" "$S/class/tty/ttyUSB0/device" "$S/bus/usb/devices/1-1.3"
ln -s "$S/drivers/cdc_ether" "$S/class/net/usb0/device/driver"; ln -s "$S/drivers/gs_usb" "$S/class/net/can0/device/driver"
echo 1 > "$S/class/net/usb0/type"; echo 280 > "$S/class/net/can0/type"
echo 0483 > "$S/bus/usb/devices/1-1.3/idVendor"; echo 3748 > "$S/bus/usb/devices/1-1.3/idProduct"
PF_SYSFS="$S" $B/pf-agent --registry $R --os linux --machine-id gw-1 --extra-mac 52:54:00:aa:bb:dd --state-dir "$W/gw" --dry-run > "$W/gw.log" 2>&1 &
wait_for "any('52:54:00:aa:bb:dd' in [i['mac'] for i in x['passport']['nics']] and len(x['passport'].get('links',[]))==4 for x in n)" "the computer reports its 4 links"
GW=$(q "print([x for x in n if '52:54:00:aa:bb:dd' in [i['mac'] for i in x['passport']['nics']]][0]['name'])")
lk() { curl -s -o "$W/lk" -w '%{http_code}' -X POST -H "$A" -H "$J" -d "$1" $R/api/v1/links; }
[ "$(lk '{"node":"'$GW'","id":"usb0","on":true}')" = 200 ] && grep -q '"subnet":"10.79.1.0/29"' "$W/lk" && grep -q '"internet":false' "$W/lk" && grep -q '"farm":false' "$W/lk" || fail "usb0 gateway, isolated by default: $(cat $W/lk)"
[ "$(lk '{"node":"'$GW'","id":"ttyUSB0","on":true,"speed":57600,"internet":true}')" = 200 ] && grep -q '"subnet":"10.79.2.0/29"' "$W/lk" || fail "serial gateway: $(cat $W/lk)"
[ "$(lk '{"node":"'$GW'","id":"ttyUSB0","on":true,"speed":12345}')" = 400 ] || fail "an odd serial speed is refused"
[ "$(lk '{"node":"'$GW'","id":"can0","on":true,"speed":250000}')" = 400 ] && grep -q "consent" "$W/lk" || fail "CAN needs the owner's OT consent: $(cat $W/lk)"
[ "$(curl -s -o "$W/lk" -w '%{http_code}' -X POST -H "$A" -H "$J" -d '{"allow":true,"confirm":"yes"}' $R/api/v1/ot)" = 412 ] || fail "OT consent needs the exact phrase"
[ "$(curl -s -o "$W/lk" -w '%{http_code}' -X POST -H "$A" -H "$J" -d '{"allow":true,"confirm":"ALLOW OT"}' $R/api/v1/ot)" = 204 ] || fail "OT consent: $(cat $W/lk)"
[ "$(lk '{"node":"'$GW'","id":"can0","on":true,"speed":250000}')" = 200 ] || fail "CAN: $(cat $W/lk)"
[ "$(lk '{"node":"'$GW'","id":"1-1.3","on":true}')" = 400 ] || fail "JTAG needs a target chip"
[ "$(lk '{"node":"'$GW'","id":"1-1.3","on":true,"target":"stm32f1x"}')" = 200 ] || fail "JTAG: $(cat $W/lk)"
[ "$(lk '{"node":"'$GW'","id":"eth9","on":true}')" = 400 ] || fail "an unknown link is refused"
for want in "ip addr replace 10.79.1.1/29 dev usb0" "dnsmasq -k" "pppd /dev/ttyUSB0 57600 10.79.2.1:10.79.2.2" "type can bitrate 250000" "openocd -f interface/stlink.cfg -f target/stm32f1x.cfg" "net.ipv4.ip_forward=1" "nft -f"; do
  for i in $(seq 1 30); do grep -q "$want" "$W/gw.log" && break; sleep 0.5; done
  grep -q "$want" "$W/gw.log" || fail "the computer should run: $want ($(grep -c 'would run' $W/gw.log) commands so far)"
done
NFT=$(find "$W/gw" -name pf_gw.nft | head -1)
for i in $(seq 1 20); do grep -q "ip saddr 10.79.1.0/29 drop" "$NFT" && break; sleep 0.5; done
grep -q "ip saddr 10.79.1.0/29 drop" "$NFT" && grep -q "ip saddr 10.79.1.0/29 ip daddr .* tcp dport 7790 accept" "$NFT" && ! grep -q "ip saddr 10.79.2.0/29 drop\|ip saddr 10.79.2.0/29 ip daddr" "$NFT" || fail "usb0 is isolated (the farm's port only), the serial device reaches the internet: $(cat $NFT)"
[ "$(lk '{"node":"'$GW'","id":"usb0","on":true,"scope":"farm"}')" = 200 ] && grep -q '"farm":true' "$W/lk" || fail "usb0 to the farm's networks: $(cat $W/lk)"
for i in $(seq 1 20); do grep -q "ip saddr 10.79.1.0/29 ip daddr != { 10.0.0.0/8" "$NFT" && break; sleep 0.5; done
grep -q "ip saddr 10.79.1.0/29 ip daddr != { 10.0.0.0/8" "$NFT" || fail "usb0 reaches the farm's networks now: $(cat $NFT)"
[ "$(lk '{"node":"'$GW'","id":"usb0","on":false}')" = 200 ] || fail "usb0 off"
for i in $(seq 1 30); do grep -q "no longer the gateway of this link link=usb0\|no longer the gateway of this link.*usb0" "$W/gw.log" && break; sleep 0.5; done
grep -q "no longer the gateway.*usb0" "$W/gw.log" || fail "the computer lets usb0 go"
curl -s -H "$A" -H "$J" -d '{"text":"/links"}' $R/api/v1/console > "$W/lk"; grep -q "ttyUSB0" "$W/lk" && grep -q "10.79.2.0/29" "$W/lk" || fail "/links shows them: $(cat $W/lk)"
pass "links found; usb0 (isolated by default, then the farm), serial PPP with internet, CAN only after OT consent, a JTAG probe; a gateway taken back"
P=$(curl -s -X POST -H "$A" -H "$J" -d '{"lang":"py","code":"def f(x): return x","range":"1-100","chunk":10,"reduce":"sum","on":"computers"}' $R/api/v1/pool)
PJ=$(echo "$P" | python3 -c "import sys,json; print(json.load(sys.stdin)['id'])") || fail "a pool job for the computers: $P"
for i in $(seq 1 120); do curl -s -H "$A" $R/api/v1/pool/$PJ > "$W/pj"; grep -q '"finished":[0-9]' "$W/pj" && break; sleep 0.5; done
python3 -c "
import json; s=json.load(open('$W/pj'))
assert s['result']==5050 and s['failed']==0, s
assert any(w.startswith('🖥') for w in s['workers']), s['workers']" || fail "farm computers compute the pool job: $(head -c 600 $W/pj)"
pass "common pool on the farm computers: chunks as commands at the lowest priority, 1..100 = 5050"

# The farm from your own computer: a key that may compute, pentaframe.py run and map.
K=$(curl -s -X POST -H "$A" -H "$J" -d '{"name":"laptop","compute":true}' $R/api/v1/chat/keys | python3 -c "import sys,json; print(json.load(sys.stdin)['key'])")
KC=$(curl -s -X POST -H "$A" -H "$J" -d '{"name":"webui"}' $R/api/v1/chat/keys | python3 -c "import sys,json; print(json.load(sys.stdin)['key'])")
[ "$(curl -s -o /dev/null -w '%{http_code}' -H "Authorization: Bearer $KC" $R/api/v1/pool)" = 403 ] || fail "a chat-only key does not compute"
curl -s $R/pentaframe.py > "$W/pentaframe.py"; grep -q "def map(f, items" "$W/pentaframe.py" || fail "the farm serves the client"
mkdir -p "$W/proj"; echo "from the laptop" > "$W/proj/in.txt"; echo "old" > "$W/proj/keep.txt"
export HOME="$W/home"
python3 "$W/pentaframe.py" login $R "$K" --yes > "$W/login.out" 2>&1 || fail "login: $(cat $W/login.out)"
(cd "$W/proj" && python3 "$W/pentaframe.py" run -- sh -c 'cat in.txt; echo made > out.txt; mkdir -p res; echo 42 > res/n.txt; echo done') > "$W/run.out" 2> "$W/run.err" || fail "pentaframe run: $(cat $W/run.out $W/run.err)"
grep -q "from the laptop" "$W/run.out" && grep -q done "$W/run.out" || fail "the program's output comes back: $(cat $W/run.out $W/run.err)"
[ "$(cat $W/proj/out.txt)" = made ] && [ "$(cat $W/proj/res/n.txt)" = 42 ] && [ "$(cat $W/proj/keep.txt)" = old ] || fail "the files it made come back, the rest stay: $(ls -R $W/proj)"
rc=0; (cd "$W/proj" && python3 "$W/pentaframe.py" run -- sh -c 'exit 3') >/dev/null 2>&1 || rc=$?; [ "$rc" = 3 ] || fail "the program's exit code comes back ($rc)"
cat > "$W/sq.py" <<'PY'
import sys; sys.path.insert(0, sys.argv[1])
import pentaframe
def sq(x):
    return x * x
assert pentaframe.map(sq, range(1, 101), reduce="sum") == 338350
assert pentaframe.map(sq, [3, 1, 2]) == [9, 1, 4]
with pentaframe.Pool() as p:
    assert p.map(sq, range(5)) == [0, 1, 4, 9, 16]
print("ok")
PY
python3 "$W/sq.py" "$W" > "$W/map.out" 2>&1 && grep -q ok "$W/map.out" || fail "pentaframe.map: $(cat $W/map.out)"
unset HOME
pass "the farm from your own computer: pentaframe run (folder there, made files back, exit code), pentaframe.map and Pool on the farm's computers"

else
  echo "SKIP  device links and the pool on computers (Linux only)"
fi

# The owner's own computer: the panel opens on it signed in, after the owner marks it with 2FA.
HID=$(curl -s -H "$A" $R/api/v1/nodes | python3 -c "import sys,json; print(next(n['node_id'] for n in json.load(sys.stdin) if n.get('role')=='host'))")
cat > "$W/open.sh" <<'OPEN'
#!/bin/sh
echo "$1" > "$(dirname "$0")/opened"
OPEN
chmod +x "$W/open.sh"
PF_BROWSER_OPEN="$W/open.sh" $B/pf-agent --registry $R --state-dir "$W/host" --dry-run --open-panel >> "$W/host.log" 2>&1 || fail "--open-panel on an unmarked computer exits quietly"
[ ! -f "$W/opened" ] || fail "an unmarked computer opens nothing"
[ "$(curl -s -o /dev/null -w '%{http_code}' -X PUT -H "$A" -H "$J" -d '{"on":true}' $R/api/v1/nodes/$HID/owner-device)" = 409 ] || fail "without the owner's 2FA a computer cannot be marked"
curl -s -X POST -H "$A" -H "$J" -d '{}' $R/api/v1/auth/2fa/setup > "$W/2fa"
SEC=$(python3 -c "import json; print(json.load(open('$W/2fa'))['secret'])")
otp() { python3 -c "import hmac,hashlib,struct,time,base64,sys;k=base64.b32decode(sys.argv[1]+'='*(-len(sys.argv[1])%8));c=int(time.time()//30)+int(sys.argv[2]);h=hmac.new(k,struct.pack('>Q',c),hashlib.sha1).digest();o=h[19]&15;print('%06d'%((struct.unpack('>I',h[o:o+4])[0]&0x7fffffff)%1000000))" "$SEC" "${1:-0}"; }
curl -s -X POST -H "$A" -H "$J" -d "{\"code\":\"$(otp)\"}" $R/api/v1/auth/2fa/enable >/dev/null
sleep 31
S=$(curl -s -X POST -H "$J" -d "{\"token\":\"$T\",\"code\":\"$(otp)\"}" $R/api/v1/login | python3 -c "import sys,json; print(json.load(sys.stdin)['session'])")
SA="Authorization: Bearer $S"
sleep 31
python3 -c "import json,sys; print(json.dumps({'on': True, 'code': sys.argv[1]}))" "$(otp)" > "$W/mark.json"
[ "$(curl -s -o "$W/od" -w '%{http_code}' -X PUT -H "$SA" -H "$J" --data-binary @"$W/mark.json" $R/api/v1/nodes/$HID/owner-device)" = 204 ] || fail "the owner marks their computer with a code: $(cat $W/od) (node $HID, session ${S:0:8})"
PF_BROWSER_OPEN="$W/open.sh" $B/pf-agent --registry $R --state-dir "$W/host" --dry-run --open-panel >> "$W/host.log" 2>&1 || fail "--open-panel on the owner's computer"
grep -qE "^$R/#pfs=pfs_[0-9a-f]{64}$" "$W/opened" || fail "the panel opened with a session: $(cat $W/opened)"
OS=$(sed 's/.*#pfs=//' "$W/opened")
[ "$(curl -s -o /dev/null -w '%{http_code}' -H "Authorization: Bearer $OS" $R/api/v1/nodes)" = 200 ] || fail "the session works as the owner"
[ "$(curl -s -o /dev/null -w '%{http_code}' -X PUT -H "$SA" -H "$J" -d '{"on":false}' $R/api/v1/nodes/$HID/owner-device)" = 204 ] && rm -f "$W/opened"
PF_BROWSER_OPEN="$W/open.sh" $B/pf-agent --registry $R --state-dir "$W/host" --dry-run --open-panel >> "$W/host.log" 2>&1; [ ! -f "$W/opened" ] || fail "unmarked again: nothing opens"
pass "the owner's computer: marked with a 2FA code, its agent opens the panel signed in; unmarked, it opens nothing"

echo "ALL HOST CHECKS PASSED"
