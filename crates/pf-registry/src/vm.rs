//! Virtual machines on farm computers: `@tiny1 /vm kali` starts a QEMU/KVM machine on that
//! computer's Debian — Kali, Debian, Ubuntu, a tiny CirrOS for a quick check, any cloud image
//! by its address, or an installer ISO (Windows, Parrot…). Its screen opens in the browser
//! (noVNC, with a password), SSH goes through a port of the computer, snapshots save and
//! roll back a lab. Memory and cores come from the command or from what the computer has free.

use crate::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Vm {
    pub name: String,
    /// The computer it runs on ("" — the main computer).
    pub node: String,
    /// kali, debian, ubuntu, cirros, an image address, or "iso".
    pub image: String,
    #[serde(default)]
    pub iso: String,
    pub mem_mb: u32,
    pub cpus: u32,
    pub disk_gb: u32,
    /// VNC display: the screen is on port 6080 + display (noVNC), SSH on 2200 + display.
    pub display: u16,
    /// The screen's password (VNC: 8 characters) and the user's (cloud images: user "pf").
    pub vnc_password: String,
    pub password: String,
    pub since: u64,
    /// "" — behind the computer (NAT, SSH through a port); "lan" — its own address in the
    /// computer's network, like one more computer (it can join the farm as one).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub net: String,
    /// lan with a cloud image: the farm's join command runs in it at first boot.
    #[serde(default)]
    pub join: bool,
}

impl Vm {
    pub fn screen_port(&self) -> u16 {
        6080 + self.display
    }
    pub fn ssh_port(&self) -> u16 {
        2200 + self.display
    }
    pub fn user(&self) -> &'static str {
        match self.image.as_str() {
            "kali" => "kali",
            "cirros" => "cirros",
            "iso" => "",
            _ => "pf",
        }
    }
}

pub const IMAGES: &[(&str, &str, &str)] = &[
    ("kali", "Kali Linux (официальный образ для QEMU, ~3 ГБ)", "Kali Linux (the official QEMU image, ~3 GB)"),
    ("debian", "Debian 12 (облачный образ)", "Debian 12 (cloud image)"),
    ("ubuntu", "Ubuntu 24.04 (облачный образ)", "Ubuntu 24.04 (cloud image)"),
    ("cirros", "CirrOS — крошечная, для проверки (20 МБ)", "CirrOS: tiny, for a check (20 MB)"),
];

/// What `/vm …` asked for.
#[derive(Debug, Default, PartialEq)]
pub struct Want {
    pub image: String,
    pub iso: String,
    pub name: String,
    pub mem_mb: u32,
    pub cpus: u32,
    pub disk_gb: u32,
    pub net: String,
    pub join: bool,
}

fn size_mb(v: &str) -> Option<u32> {
    let v = v.trim().to_lowercase();
    if let Some(g) = v.strip_suffix('g').or_else(|| v.strip_suffix("gb")) {
        return g.parse::<f32>().ok().map(|g| (g * 1024.0) as u32);
    }
    v.strip_suffix('m').or_else(|| v.strip_suffix("mb")).unwrap_or(&v).parse().ok()
}

pub fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 20 && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') && !n.starts_with('-')
}

/// "kali mem=4G cpus=2 disk=40 name=lab", "iso=/srv/nas/win11.iso mem=8G disk=64",
/// "image=https://…/x.qcow2".
pub fn parse(args: &str) -> Result<Want, String> {
    let mut w = Want::default();
    for a in args.split_whitespace() {
        let (k, v) = a.split_once('=').unwrap_or(("", a));
        match k.to_lowercase().as_str() {
            "" if IMAGES.iter().any(|i| i.0 == v.to_lowercase()) => w.image = v.to_lowercase(),
            "" if v.starts_with("https://") => w.image = v.to_string(),
            "image" if v.starts_with("https://") || IMAGES.iter().any(|i| i.0 == v) => w.image = v.to_string(),
            "iso" if v.starts_with('/') && v.ends_with(".iso") && !v.contains("..") => {
                w.image = "iso".into();
                w.iso = v.to_string();
            }
            "name" => w.name = v.to_lowercase(),
            "mem" | "ram" => w.mem_mb = size_mb(v).ok_or("mem: 2G, 4096…")?,
            "cpus" | "cpu" | "cores" => w.cpus = v.parse().map_err(|_| "cpus: a number")?,
            "disk" => w.disk_gb = v.trim_end_matches(['g', 'G']).parse().map_err(|_| "disk: gigabytes, 40")?,
            "net" if v == "lan" || v == "nat" => w.net = if v == "lan" { "lan".into() } else { String::new() },
            "" if v == "lan" => w.net = "lan".into(),
            // A separate computer of the farm: in the network, joined at first boot.
            "" if v == "join" || v == "node" => {
                w.net = "lan".into();
                w.join = true;
            }
            _ => return Err(format!("not understood: {a}")),
        }
    }
    if w.image.is_empty() {
        return Err("which system: kali, debian, ubuntu, cirros, image=https://… or iso=/path/x.iso".into());
    }
    if w.image.starts_with("https://") && (w.image.len() > 300 || w.image.contains(['\'', '"', ' ', '`', '$', '\\'])) {
        return Err("a strange image address".into());
    }
    if w.iso.contains(['\'', '"', ' ', '`', '$', '\\']) {
        return Err("a strange ISO path".into());
    }
    if !w.name.is_empty() && !valid_name(&w.name) {
        return Err("name: small latin letters, digits and -, up to 20".into());
    }
    if w.mem_mb != 0 && !(256..=262_144).contains(&w.mem_mb) {
        return Err("mem: 256 MB to 256 GB".into());
    }
    if w.cpus > 64 || w.disk_gb > 2048 {
        return Err("up to 64 cores and 2 TB".into());
    }
    if w.image == "iso" && w.disk_gb == 0 {
        w.disk_gb = 40;
    }
    Ok(w)
}

pub(crate) fn password(n: usize) -> String {
    const A: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    let mut r = rand::thread_rng();
    (0..n).map(|_| A[rand::Rng::gen_range(&mut r, 0..A.len())] as char).collect()
}

#[cfg(test)]
pub fn env(v: &Vm) -> String {
    env_join(v, "")
}

/// The machine's own MAC in the network (lan): the same every start, so it keeps its address.
pub fn mac(v: &Vm) -> String {
    let h = crate::sha256_hex(&format!("pf-vm {} {}", v.node, v.name));
    format!("52:54:00:{}:{}:{}", &h[0..2], &h[2..4], &h[4..6])
}

/// With the farm's join command for a machine that joins as a computer of its own.
pub fn env_join(v: &Vm, join: &str) -> String {
    format!(
        "NAME='{}' IMAGE='{}' ISO='{}' MEM='{}' CPUS='{}' DISK='{}' DISP='{}' VNCPASS='{}' PASS='{}' NET='{}' MAC='{}' JOIN='{}'",
        v.name,
        v.image,
        v.iso,
        v.mem_mb,
        v.cpus,
        v.disk_gb,
        v.display,
        v.vnc_password,
        v.password,
        v.net,
        mac(v),
        if v.join { join.replace('\'', "") } else { String::new() }
    )
}

/// Installs QEMU and noVNC if needed, gets the image, makes the disk (over the image, so the
/// image stays clean), starts the machine and its screen.
pub const VM_UP: &str = r#"
set -e
export DEBIAN_FRONTEND=noninteractive
B=/var/lib/pf-vm; D=$B/$NAME; mkdir -p $B/images $D; chmod 700 $D
# What VMs need, installed by a unit of its own (no time limit, a slow line gets there in the end).
NEED=""
command -v qemu-system-x86_64 >/dev/null || NEED="$NEED qemu-system-x86 qemu-utils"
command -v cloud-localds >/dev/null || NEED="$NEED cloud-image-utils"
command -v websockify >/dev/null && [ -d /usr/share/novnc ] || NEED="$NEED novnc websockify"
command -v socat >/dev/null || NEED="$NEED socat"
if [ -n "$NEED" ]; then
  if systemctl is-failed --quiet pf-vm-deps 2>/dev/null; then systemctl reset-failed pf-vm-deps; echo "NOPKG$NEED"; exit 7; fi
  systemctl is-active --quiet pf-vm-deps 2>/dev/null || systemd-run --quiet --unit pf-vm-deps --setenv DEBIAN_FRONTEND=noninteractive sh -c "apt-get -o DPkg::Lock::Timeout=600 install -y -qq $NEED || { apt-get update -qq; apt-get -o DPkg::Lock::Timeout=600 install -y -qq $NEED; }"
  for i in $(seq 1 60); do systemctl is-active --quiet pf-vm-deps || break; sleep 3; done
  if systemctl is-active --quiet pf-vm-deps; then echo "INSTALLING$NEED"; exit 8; fi
  command -v qemu-system-x86_64 >/dev/null || { echo "NOPKG$NEED"; exit 7; }
fi
AV=$(awk '/MemAvailable/{print int($2/1024)}' /proc/meminfo)
[ "$MEM" -gt 0 ] || { MEM=$((AV / 2)); [ $MEM -gt 4096 ] && MEM=4096; [ $MEM -lt 512 ] && MEM=512; }
[ "$CPUS" -gt 0 ] || { CPUS=$(( $(nproc) / 2 )); [ $CPUS -lt 1 ] && CPUS=1; }
if [ "$AV" -lt $((MEM + 256)) ]; then echo "NOMEM not enough memory: $AV MB free, the VM wants $MEM MB (mem=… for less)"; exit 6; fi
ACC=""; if [ -w /dev/kvm ]; then ACC="-enable-kvm -cpu host"; else echo "NOTE no KVM here: the VM runs slowly (turn on VT-x / AMD-V in the BIOS)"; fi
fetch() { [ -s "$2" ] || { curl -fL --retry 3 -s -o "$2.part" "$1" && mv "$2.part" "$2"; }; }
CI=1
case "$IMAGE" in
  debian) BASE=$B/images/debian-12.qcow2; fetch https://cloud.debian.org/images/cloud/bookworm/latest/debian-12-genericcloud-amd64.qcow2 $BASE ;;
  ubuntu) BASE=$B/images/ubuntu-24.04.img; fetch https://cloud-images.ubuntu.com/noble/current/noble-server-cloudimg-amd64.img $BASE ;;
  cirros) BASE=$B/images/cirros-0.6.2.img; fetch https://download.cirros-cloud.net/0.6.2/cirros-0.6.2-x86_64-disk.img $BASE; CI=0 ;;
  kali)   BASE=$B/images/kali.qcow2; CI=0
          if [ ! -s $BASE ]; then
            command -v 7z >/dev/null || apt_i p7zip-full
            F=$(curl -fsSL https://cdimage.kali.org/current/ | grep -o 'kali-linux-[0-9.]*-qemu-amd64.7z' | head -1)
            [ -n "$F" ] || { echo "no Kali QEMU image on cdimage.kali.org/current"; exit 3; }
            fetch https://cdimage.kali.org/current/$F $B/images/$F
            7z e -so $B/images/$F '*.qcow2' > $BASE.part && mv $BASE.part $BASE; rm -f $B/images/$F
          fi ;;
  iso)    BASE=""; CI=0; [ -s "$ISO" ] || { echo "no such ISO on this computer: $ISO"; exit 3; } ;;
  https://*) BASE=$B/images/$(printf %s "$IMAGE" | sha256sum | cut -c1-16).img; fetch "$IMAGE" $BASE ;;
  *) echo "unknown image $IMAGE"; exit 2 ;;
esac
if [ ! -f $D/disk.qcow2 ]; then
  if [ -n "$BASE" ]; then
    # The image's own format (qcow2, raw…): the first line of the plain output. The JSON lists
    # nested layers too ("format": "file" first on QEMU 10), which made the disk unbootable.
    FMT=$(qemu-img info $BASE | sed -n 's/^file format: *//p' | head -1)
    [ -n "$FMT" ] || FMT=raw
    qemu-img create -q -f qcow2 -F "$FMT" -b $BASE $D/disk.qcow2
    [ "$DISK" -gt 0 ] && qemu-img resize -q $D/disk.qcow2 ${DISK}G 2>/dev/null || true
  else
    qemu-img create -q -f qcow2 $D/disk.qcow2 ${DISK}G
  fi
fi
SEED=""
if [ "$CI" = 1 ]; then
  if [ ! -f $D/seed.img ]; then
    printf '#cloud-config\nhostname: %s\nusers:\n  - name: pf\n    groups: sudo\n    shell: /bin/bash\n    sudo: "ALL=(ALL) NOPASSWD:ALL"\n    lock_passwd: false\n    plain_text_passwd: "%s"\nssh_pwauth: true\n' "$NAME" "$PASS" > $D/user-data
    # A machine that joins the farm as a computer of its own: the farm's join command once.
    [ -n "$JOIN" ] && printf 'runcmd:\n  - [sh, -c, "%s"]\n' "$JOIN" >> $D/user-data
    printf 'instance-id: %s\nlocal-hostname: %s\n' "$NAME" "$NAME" > $D/meta-data
    cloud-localds $D/seed.img $D/user-data $D/meta-data
  fi
  SEED="-drive file=$D/seed.img,if=virtio,format=raw,readonly=on"
fi
CD=""; [ "$IMAGE" = iso ] && CD="-cdrom $ISO -boot order=cd,once=d"
systemctl stop pf-vnc-$NAME pf-vm-$NAME >/dev/null 2>&1 || true
systemctl reset-failed pf-vnc-$NAME pf-vm-$NAME >/dev/null 2>&1 || true
rm -f $D/mon
# A disk made before the format fix points at its image as "file" (raw): it never booted, so
# its metadata is put right (nothing of the machine is lost).
if [ -n "$BASE" ] && qemu-img info -U $D/disk.qcow2 2>/dev/null | grep -q '^backing file format: file'; then
  F2=$(qemu-img info $BASE | sed -n 's/^file format: *//p' | head -1)
  if [ -n "$F2" ] && [ "$F2" != raw ]; then
    qemu-img rebase -u -F "$F2" -b $BASE $D/disk.qcow2
    # It was also made as small as the image file: back to the image's own size (or more).
    VS=$(qemu-img info $BASE | sed -n 's/^virtual size:.*(\([0-9]*\) bytes).*/\1/p' | head -1)
    [ -n "$VS" ] && qemu-img resize -q $D/disk.qcow2 "$VS" 2>/dev/null
    [ "$DISK" -gt 0 ] && qemu-img resize -q $D/disk.qcow2 ${DISK}G 2>/dev/null
    echo "NOTE the machine's disk was repaired (image format)"
  fi
fi
if [ "$NET" = lan ]; then
  # Its own address in the computer's network: a macvtap on the main network card. (The
  # computer itself does not reach the machine this way; everything else in the network does.)
  DEV=$(ip -4 route show default | awk '{print $5; exit}')
  [ -n "$DEV" ] || { echo "no network card with a default route for net=lan"; exit 5; }
  TAP=pfv$DISP
  ip link show $TAP >/dev/null 2>&1 || ip link add link $DEV name $TAP type macvtap mode bridge
  ip link set $TAP address $MAC up
  IDX=$(cat /sys/class/net/$TAP/ifindex)
  systemd-run --quiet --unit pf-vm-$NAME --collect sh -c "exec qemu-system-x86_64 $ACC -name $NAME -machine q35 -m $MEM -smp $CPUS \
    -drive file=$D/disk.qcow2,if=virtio $SEED $CD \
    -netdev tap,id=n0,fd=3 -device virtio-net-pci,netdev=n0,mac=$MAC \
    -vnc 127.0.0.1:$DISP,password=on -monitor unix:$D/mon,server,nowait -usb -device usb-tablet -vga std 3<>/dev/tap$IDX"
else
systemd-run --quiet --unit pf-vm-$NAME --collect qemu-system-x86_64 $ACC -name $NAME -machine q35 -m $MEM -smp $CPUS \
  -drive file=$D/disk.qcow2,if=virtio $SEED $CD \
  -nic user,model=virtio-net-pci,hostfwd=tcp:0.0.0.0:$((2200 + DISP))-:22 \
  -vnc 127.0.0.1:$DISP,password=on -monitor unix:$D/mon,server,nowait -usb -device usb-tablet -vga std
fi
for i in $(seq 1 20); do [ -S $D/mon ] && break; sleep 0.5; done
systemctl is-active --quiet pf-vm-$NAME || { journalctl -u pf-vm-$NAME -n 20 --no-pager; exit 4; }
printf 'change vnc password %s\n' "$VNCPASS" | socat - UNIX-CONNECT:$D/mon >/dev/null
systemd-run --quiet --unit pf-vnc-$NAME --collect websockify --web /usr/share/novnc 0.0.0.0:$((6080 + DISP)) 127.0.0.1:$((5900 + DISP)) >/dev/null
echo "MEM $MEM CPUS $CPUS"
echo "VM UP"
"#;

/// Powers the machine off politely (30 s), then for good.
pub const VM_STOP: &str = r#"
D=/var/lib/pf-vm/$NAME
if systemctl is-active --quiet pf-vm-$NAME; then
  printf 'system_powerdown\n' | socat - UNIX-CONNECT:$D/mon >/dev/null 2>&1 || true
  for i in $(seq 1 30); do systemctl is-active --quiet pf-vm-$NAME || break; sleep 1; done
fi
systemctl stop pf-vnc-$NAME pf-vm-$NAME >/dev/null 2>&1 || true
echo "VM STOPPED"
"#;

pub const VM_DELETE: &str = r#"
systemctl stop pf-vnc-$NAME pf-vm-$NAME >/dev/null 2>&1 || true
ip link del pfv$DISP 2>/dev/null || true
rm -rf /var/lib/pf-vm/$NAME
echo "VM DELETED"
"#;

/// Snapshots: with the machine running, of everything including its memory (savevm);
/// stopped, of the disk.
pub const VM_SNAP: &str = r#"
D=/var/lib/pf-vm/$NAME
case "$ACT" in
  save)    if systemctl is-active --quiet pf-vm-$NAME; then printf 'savevm %s\n' "$LABEL" | socat - UNIX-CONNECT:$D/mon; sleep 1; else qemu-img snapshot -c "$LABEL" $D/disk.qcow2; fi ;;
  restore) if systemctl is-active --quiet pf-vm-$NAME; then printf 'loadvm %s\n' "$LABEL" | socat - UNIX-CONNECT:$D/mon; else qemu-img snapshot -a "$LABEL" $D/disk.qcow2; fi ;;
  drop)    if systemctl is-active --quiet pf-vm-$NAME; then printf 'delvm %s\n' "$LABEL" | socat - UNIX-CONNECT:$D/mon; else qemu-img snapshot -d "$LABEL" $D/disk.qcow2; fi ;;
esac
echo "--- snapshots"
qemu-img snapshot -U -l $D/disk.qcow2 2>/dev/null | awk 'NR>2 {print $2}'
"#;

/// One line per machine of this computer: name and state.
pub const VM_STATE: &str = r#"
for d in /var/lib/pf-vm/*/; do n=$(basename $d); [ "$n" = images ] && continue
  echo "$n $(systemctl is-active pf-vm-$n 2>/dev/null) $(qemu-img snapshot -U -l $d/disk.qcow2 2>/dev/null | awk 'NR>2 {printf "%s,", $2}')"; done
"#;

/// A new machine: picks the name, the screen number and passwords; runs it.
pub async fn create(st: &AppState, node: &str, w: Want) -> Result<(Vm, String), AppError> {
    if !st.settings.read().unwrap().options.vms {
        return Err(err(StatusCode::LOCKED, "virtual machines are off (Options)"));
    }
    let node = if node.is_empty() { String::new() } else { resolve_node(st, node) };
    let s = st.settings.read().unwrap().clone();
    let base = if w.image.starts_with("https://") { "vm".to_string() } else { w.image.clone() };
    let name =
        if w.name.is_empty() { (1..).map(|i| format!("{base}{i}")).find(|n| !s.vms.iter().any(|v| &v.name == n)).unwrap_or_default() } else { w.name.clone() };
    if s.vms.iter().any(|v| v.name == name) {
        return Err(err(StatusCode::CONFLICT, "a machine with this name exists: name=… or /vm start"));
    }
    let display = (1u16..60)
        .find(|d| !s.vms.iter().any(|v| v.node == node && v.display == *d))
        .ok_or_else(|| err(StatusCode::CONFLICT, "60 machines on one computer at most"))?;
    let mut vm = Vm {
        name,
        node: node.clone(),
        image: w.image,
        iso: w.iso,
        mem_mb: w.mem_mb,
        cpus: w.cpus,
        disk_gb: w.disk_gb,
        net: w.net,
        join: w.join,
        display,
        vnc_password: password(8),
        password: password(14),
        since: now(),
    };
    // Kept from the start: a long first download that is cut off goes on with /vm start.
    let mut s = st.settings.read().unwrap().clone();
    s.vms.push(vm.clone());
    st.save_settings(s)?;
    let out = match run(st, &vm, VM_UP, "").await {
        Ok(o) => o,
        Err(AppError(c, e)) => {
            if e.contains("not enough memory") || e.contains("unknown image") || e.contains("no such ISO") {
                let mut s = st.settings.read().unwrap().clone();
                s.vms.retain(|v| v.name != vm.name);
                st.save_settings(s)?;
                return Err(AppError(c, e));
            }
            return Err(AppError(c, format!("{e}\n(the machine {} is kept: /vm start {} tries again, /vm delete {} removes it)", vm.name, vm.name, vm.name)));
        }
    };
    remember_size(st, &mut vm, &out)?;
    tracing::warn!(vm = %vm.name, node = %vm.node, image = %vm.image, "virtual machine created");
    Ok((vm, out))
}

async fn run(st: &AppState, vm: &Vm, script: &str, extra: &str) -> Result<String, AppError> {
    let node = (!vm.node.is_empty()).then_some(vm.node.as_str());
    let join = if vm.join { crate::join_command_lan(st).unwrap_or_default() } else { String::new() };
    let (code, out) = brain_exec(st, node, &format!("export {} {extra}\n{script}", env_join(vm, &join)), None).await;
    if code != 0 {
        let why = out
            .lines()
            .find_map(|l| l.strip_prefix("NOMEM ").map(String::from))
            .or_else(|| {
                out.lines().find_map(|l| l.strip_prefix("INSTALLING ")).map(|p| {
                    format!(
                        "installing what virtual machines need ({p}): it goes on in the background, try again in a few minutes: /vm start {n} / ставлю нужное для виртуальных машин ({p}) в фоне — повторите через несколько минут: /vm start {n}",
                        n = vm.name
                    )
                })
            })
            .or_else(|| {
                out.lines().find_map(|l| l.strip_prefix("NOPKG ")).map(|p| {
                    format!(
                        "could not install {p} (no internet, or the download took too long on a slow line). Try again: /vm start {n} — the download goes on where it stopped / не удалось поставить {p} (нет интернета или медленная линия): /vm start {n} докачает",
                        n = vm.name
                    )
                })
            })
            .unwrap_or_else(|| if out.trim().is_empty() { format!("no output (a time limit? try again: /vm start {})", vm.name) } else { brain::tail(&out, 900) });
        // Still installing what VMs need: not a failure, a wait.
        if out.lines().any(|l| l.starts_with("INSTALLING ")) {
            return Err(AppError(StatusCode::ACCEPTED, format!("⏳ {why}")));
        }
        return Err(AppError(StatusCode::BAD_GATEWAY, format!("the machine did not start (exit {code}): {why}")));
    }
    Ok(out)
}

/// The memory and cores the machine was started with ("MEM 512 CPUS 1"), kept for /vm list.
fn remember_size(st: &AppState, vm: &mut Vm, out: &str) -> Result<(), AppError> {
    let Some((mem, cpus)) = size_of(out) else { return Ok(()) };
    vm.mem_mb = mem;
    vm.cpus = cpus;
    let mut s = st.settings.read().unwrap().clone();
    if let Some(x) = s.vms.iter_mut().find(|x| x.name == vm.name) {
        x.mem_mb = mem;
        x.cpus = cpus;
    }
    st.save_settings(s)?;
    Ok(())
}

pub fn size_of(out: &str) -> Option<(u32, u32)> {
    let l = out.lines().find(|l| l.starts_with("MEM "))?;
    let v: Vec<&str> = l.split_whitespace().collect();
    Some((v.get(1)?.parse().ok()?, v.get(3)?.parse().ok()?))
}

pub fn find(st: &AppState, name: &str) -> Result<Vm, AppError> {
    st.settings.read().unwrap().vms.iter().find(|v| v.name == name).cloned().ok_or_else(|| err(StatusCode::NOT_FOUND, "no such machine: /vm list"))
}

pub async fn act(st: &AppState, name: &str, what: &str, label: &str) -> Result<String, AppError> {
    let vm = find(st, name)?;
    match what {
        "start" => {
            if !st.settings.read().unwrap().options.vms {
                return Err(err(StatusCode::LOCKED, "virtual machines are off (Options)"));
            }
            let out = run(st, &vm, VM_UP, "").await?;
            // Made with the sizes left to the computer and started later: what it really got.
            remember_size(st, &mut vm.clone(), &out)?;
            Ok(out)
        }
        "stop" => run(st, &vm, VM_STOP, "").await,
        "delete" => {
            let out = run(st, &vm, VM_DELETE, "").await?;
            let mut s = st.settings.read().unwrap().clone();
            s.vms.retain(|v| v.name != name);
            st.save_settings(s)?;
            tracing::warn!(vm = %name, "virtual machine deleted");
            Ok(out)
        }
        "save" | "restore" | "drop" => {
            let label = if label.is_empty() && what == "save" { format!("s{}", now() % 1_000_000) } else { label.to_string() };
            if label.is_empty() || label.len() > 32 || !label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                return Err(err(StatusCode::BAD_REQUEST, "a snapshot name: latin letters, digits, - and _"));
            }
            run(st, &vm, VM_SNAP, &format!("ACT='{what}' LABEL='{label}'")).await
        }
        _ => Err(err(StatusCode::BAD_REQUEST, "start, stop, delete, save, restore, drop")),
    }
}

/// The computer's address for the screen link.
pub fn host_of(st: &AppState, vm: &Vm) -> String {
    let rows = st.db.lock().unwrap().list().unwrap_or_default();
    let row = if vm.node.is_empty() { rows.iter().find(|n| n.control_actual) } else { rows.iter().find(|n| n.name == vm.node) };
    row.and_then(|n| n.last_ip.clone().or_else(|| n.address.clone())).unwrap_or_else(|| "127.0.0.1".into())
}

pub fn screen_url(st: &AppState, vm: &Vm) -> String {
    format!("http://{}:{}/vnc.html?autoconnect=1&resize=scale", host_of(st, vm), vm.screen_port())
}

/// State of every machine: (name -> (running, snapshots)), asked of each computer.
pub async fn states(st: &AppState) -> std::collections::HashMap<String, (bool, Vec<String>)> {
    let vms = st.settings.read().unwrap().vms.clone();
    let mut nodes: Vec<String> = vms.iter().map(|v| v.node.clone()).collect();
    nodes.sort();
    nodes.dedup();
    let mut out = std::collections::HashMap::new();
    for n in nodes {
        let (_, text) = brain_exec(st, (!n.is_empty()).then_some(n.as_str()), VM_STATE, None).await;
        for l in text.lines() {
            let mut w = l.split_whitespace();
            if let (Some(name), Some(state)) = (w.next(), w.next()) {
                let snaps = w.next().unwrap_or("").split(',').filter(|x| !x.is_empty()).map(String::from).collect();
                out.insert(name.to_string(), (state == "active", snaps));
            }
        }
    }
    out
}

// ---------- the panel ----------

pub async fn list(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let admin = accounts::is_admin(&st, &headers) || accounts::who(&st, &headers).is_some_and(|(_, r)| r == "operator");
    let vms = st.settings.read().unwrap().vms.clone();
    let states = states(&st).await;
    let v: Vec<_> = vms
        .iter()
        .map(|vm| {
            let (on, snaps) = states.get(&vm.name).cloned().unwrap_or_default();
            serde_json::json!({
                "name": vm.name, "node": vm.node, "image": vm.image, "iso": vm.iso, "mem_mb": vm.mem_mb, "cpus": vm.cpus, "disk_gb": vm.disk_gb,
                "running": on, "snapshots": snaps, "screen": screen_url(&st, vm), "ssh": if vm.net == "lan" { format!("ssh {}@<address> (MAC {})", vm.user(), mac(vm)) } else { format!("ssh -p {} {}@{}", vm.ssh_port(), vm.user(), host_of(&st, vm)) }, "net": vm.net, "join": vm.join,
                "user": vm.user(),
                // Passwords: for those who may use the machine.
                "vnc_password": if admin { vm.vnc_password.clone() } else { String::new() },
                "password": if admin && vm.user() == "pf" { vm.password.clone() } else { String::new() },
            })
        })
        .collect();
    let images: Vec<_> = IMAGES.iter().map(|i| serde_json::json!({ "id": i.0, "ru": i.1, "en": i.2 })).collect();
    Ok(Json(serde_json::json!({ "vms": v, "images": images, "on": st.settings.read().unwrap().options.vms })))
}

#[derive(Deserialize)]
pub struct NewReq {
    #[serde(default)]
    node: String,
    /// The same words as /vm: "kali mem=4G cpus=2".
    spec: String,
}

pub async fn new(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<NewReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let w = parse(&r.spec).map_err(|e| err(StatusCode::BAD_REQUEST, &e))?;
    let (vm, out) = create(&st, &r.node, w).await?;
    Ok(Json(serde_json::json!({ "name": vm.name, "output": brain::tail(&out, 1500) })))
}

#[derive(Deserialize)]
pub struct ActReq {
    what: String,
    #[serde(default)]
    label: String,
}

pub async fn action(State(st): State<Shared>, Path(name): Path<String>, headers: HeaderMap, Json(r): Json<ActReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let out = act(&st, &name, &r.what, &r.label).await?;
    Ok(Json(serde_json::json!({ "output": brain::tail(&out, 1500) })))
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_size_it_started_with() {
        assert_eq!(size_of("INSTALLING qemu\nMEM 512 CPUS 1\nVM UP"), Some((512, 1)));
        assert_eq!(size_of("VM UP"), None);
    }

    use super::*;

    #[test]
    fn parse_words() {
        let w = parse("kali mem=4G cpus=2 disk=40 name=lab").unwrap();
        assert_eq!((w.image.as_str(), w.mem_mb, w.cpus, w.disk_gb, w.name.as_str()), ("kali", 4096, 2, 40, "lab"));
        let w = parse("iso=/srv/nas/win11.iso mem=8192").unwrap();
        assert_eq!((w.image.as_str(), w.iso.as_str(), w.disk_gb), ("iso", "/srv/nas/win11.iso", 40));
        assert!(parse("https://cloud.example.org/x.qcow2").is_ok());
        assert!(parse("").is_err() && parse("windows").is_err() && parse("kali mem=1").is_err());
        assert!(parse("image=https://x/$(id)").is_err() && parse("iso=../x.iso").is_err() && parse("kali name=Lab!").is_err());
        let v = Vm { name: "k1".into(), image: "kali".into(), display: 3, ..Default::default() };
        assert_eq!((v.screen_port(), v.ssh_port(), v.user()), (6083, 2203, "kali"));
        assert!(env(&v).contains("DISP='3'"));
    }

    #[test]
    fn lan_and_join() {
        let w = parse("debian join mem=2G").unwrap();
        assert_eq!((w.net.as_str(), w.join), ("lan", true));
        let w = parse("kali net=lan").unwrap();
        assert_eq!((w.net.as_str(), w.join), ("lan", false));
        let v = Vm { name: "k1".into(), net: "lan".into(), display: 2, ..Default::default() };
        let m = mac(&v);
        assert!(m.starts_with("52:54:00:") && m.len() == 17 && m == mac(&v));
        assert!(env_join(&Vm { join: true, ..v.clone() }, "curl -sfL http://x:8080/install-node.sh | sh").contains("NET='lan'"));
    }
}
