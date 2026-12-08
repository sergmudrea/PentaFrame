//! USB flash drives and disks plugged into a farm computer: "/usb" lists them, "/usb mount sdb1"
//! makes one usable (for backups, or to copy files) at /mnt/usb/<its label>, "/usb eject sdb1"
//! writes everything out and lets it go. Nothing is ever formatted here.

use crate::*;

/// The computer's disks as JSON (partitions under their disk).
const LIST: &str = "lsblk -J -p -o NAME,TRAN,TYPE,SIZE,FSTYPE,LABEL,MOUNTPOINT,MODEL 2>/dev/null";

/// The partitions of USB disks: (device, size, fs, label, mountpoint, model).
fn usb_parts(json: &str) -> Vec<[String; 6]> {
    let v: serde_json::Value = serde_json::from_str(json.trim()).unwrap_or_default();
    let s = |x: &serde_json::Value| x.as_str().unwrap_or("").to_string();
    let mut out = vec![];
    for d in v["blockdevices"].as_array().into_iter().flatten() {
        if d["tran"] != "usb" || d["type"] != "disk" {
            continue;
        }
        for p in d["children"].as_array().into_iter().flatten() {
            out.push([s(&p["name"]), s(&p["size"]), s(&p["fstype"]), s(&p["label"]), s(&p["mountpoint"]), s(&d["model"])]);
        }
    }
    out
}

fn valid_dev(dev: &str) -> bool {
    let d = dev.trim_start_matches("/dev/");
    !d.is_empty() && d.len() < 32 && d.chars().all(|c| c.is_ascii_alphanumeric())
}

pub async fn list(st: &AppState, node: &str, ru: bool) -> String {
    let node_arg = (!node.is_empty()).then_some(node);
    let (_, out) = brain_exec(st, node_arg, LIST, None).await;
    let rows = usb_parts(out.get(out.find('{').unwrap_or(0)..).unwrap_or(""));
    let on = if node.is_empty() { String::new() } else { format!(" @{node}") };
    if rows.is_empty() {
        return if ru {
            format!("💾 USB-дисков{on} нет. Вставьте флешку (в виртуальной машине: Устройства → USB → выбрать её).")
        } else {
            format!("💾 No USB disks{on}. Plug a flash drive in (in a virtual machine: Devices → USB → pick it).")
        };
    }
    let mut t = if ru { format!("💾 USB-диски{on}:\n") } else { format!("💾 USB disks{on}:\n") };
    for r in &rows {
        let [dev, size, fs, label, mnt, model] = r;
        let name = dev.trim_start_matches("/dev/");
        let what = [label.as_str(), model.as_str()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" · ");
        let state = if mnt.is_empty() {
            if ru {
                format!("не подключён — /usb{on} mount {name}")
            } else {
                format!("not mounted — /usb{on} mount {name}")
            }
        } else if ru {
            format!("подключён: {mnt} — отключить: /usb{on} eject {name}")
        } else {
            format!("mounted: {mnt} — let go: /usb{on} eject {name}")
        };
        t.push_str(&format!("• {name} {size} {fs} {what}\n   {state}\n"));
    }
    t.push_str(if ru {
        "Для резервных копий: Доступ → Резервные копии → папка /mnt/usb/<имя>/pentaframe. Ничего не форматируется."
    } else {
        "For backups: Access → Backups → folder /mnt/usb/<name>/pentaframe. Nothing is formatted."
    });
    t
}

/// Mounts a partition at /mnt/usb/<label or name> (FAT/exFAT/NTFS readable and writable by root).
pub async fn mount(st: &AppState, node: &str, dev: &str, ru: bool) -> String {
    if !valid_dev(dev) {
        return if ru {
            "⚠️ Укажите раздел из списка /usb, например sdb1".into()
        } else {
            "⚠️ Name a partition from /usb, e.g. sdb1".into()
        };
    }
    let d = dev.trim_start_matches("/dev/");
    let script = format!(
        r#"set -e
D=/dev/{d}
[ "$(lsblk -ndo TRAN "$(lsblk -nrpo PKNAME "$D" 2>/dev/null | head -1)" 2>/dev/null)" = usb ] || {{ echo "NOTUSB"; exit 3; }}
M=$(lsblk -nro MOUNTPOINT "$D" | head -1); [ -n "$M" ] && {{ echo "AT $M"; exit 0; }}
L=$(lsblk -nro LABEL "$D" | head -1 | sed 's/\\x20/-/g; s/[^A-Za-z0-9._-]//g'); [ -n "$L" ] || L={d}
P=/mnt/usb/$L; mkdir -p "$P"
FS=$(lsblk -nro FSTYPE "$D" | head -1)
case "$FS" in
  vfat|exfat) mount -o rw,noatime,umask=0002 "$D" "$P" ;;
  ntfs|ntfs3) mount -t ntfs3 -o rw,noatime "$D" "$P" 2>/dev/null || mount -o rw,noatime "$D" "$P" ;;
  "") echo "NOFS"; rmdir "$P" 2>/dev/null; exit 4 ;;
  *) mount -o rw,noatime "$D" "$P" ;;
esac
echo "AT $P $(df -h "$P" | awk 'NR==2 {{print $4}}')""#
    );
    let node_arg = (!node.is_empty()).then_some(node);
    let (code, out) = brain_exec(st, node_arg, &script, None).await;
    let last = out.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
    if code == 0 {
        if let Some(rest) = last.strip_prefix("AT ") {
            let mut p = rest.split_whitespace();
            let path = p.next().unwrap_or("");
            let free = p.next().unwrap_or("?");
            return if ru {
                format!("💾 {d} подключён: {path} (свободно {free}).\nКопии на неё: Доступ → Резервные копии → Куда: папка {path}/pentaframe. Перед тем как вынуть: /usb eject {d}")
            } else {
                format!("💾 {d} is mounted: {path} ({free} free).\nBackups to it: Access → Backups → Where: folder {path}/pentaframe. Before you pull it out: /usb eject {d}")
            };
        }
    }
    match last.as_str() {
        "NOTUSB" => {
            if ru {
                format!("⚠️ {d} — не USB-диск: здесь подключаются только флешки и USB-диски")
            } else {
                format!("⚠️ {d} is not a USB disk: only flash drives and USB disks are mounted here")
            }
        }
        "NOFS" => {
            if ru {
                format!("⚠️ На {d} нет файловой системы. Отформатируйте её на своём компьютере (exFAT подходит везде) — ферма диски не форматирует.")
            } else {
                format!("⚠️ {d} has no file system. Format it on your own computer (exFAT works everywhere): the farm never formats disks.")
            }
        }
        _ => format!("⚠️ {}", brain::tail(out.trim(), 400)),
    }
}

/// Writes everything out and unmounts (the drive can be pulled out after this).
pub async fn eject(st: &AppState, node: &str, dev: &str, ru: bool) -> String {
    if !valid_dev(dev) {
        return if ru {
            "⚠️ Укажите раздел из списка /usb, например sdb1".into()
        } else {
            "⚠️ Name a partition from /usb, e.g. sdb1".into()
        };
    }
    let d = dev.trim_start_matches("/dev/");
    let script = format!(
        r#"D=/dev/{d}
M=$(lsblk -nro MOUNTPOINT "$D" | head -1)
[ -z "$M" ] && {{ echo "NOTMOUNTED"; exit 0; }}
case "$M" in /mnt/usb/*) ;; *) echo "NOTOURS $M"; exit 5 ;; esac
sync; umount "$M" && rmdir "$M" 2>/dev/null; echo "DONE""#
    );
    let node_arg = (!node.is_empty()).then_some(node);
    let (_, out) = brain_exec(st, node_arg, &script, None).await;
    let last = out.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
    match last.as_str() {
        "DONE" | "NOTMOUNTED" => {
            if ru {
                format!("✅ {d} отключён: можно вынимать.")
            } else {
                format!("✅ {d} is let go: you can pull it out.")
            }
        }
        l if l.starts_with("NOTOURS") => {
            if ru {
                format!("⚠️ {d} подключён не фермой ({}): его не трогаю", &l[8..])
            } else {
                format!("⚠️ {d} was not mounted by the farm ({}): left alone", &l[8..])
            }
        }
        _ => {
            if ru {
                format!("⚠️ Не отключился (диск занят? копия идёт?): {}", brain::tail(out.trim(), 300))
            } else {
                format!("⚠️ Could not let go (busy? a backup running?): {}", brain::tail(out.trim(), 300))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices() {
        assert!(valid_dev("sdb1") && valid_dev("/dev/nvme1n1p2"));
        assert!(!valid_dev("sdb1; rm -rf /") && !valid_dev("../x") && !valid_dev(""));
        let j = r#"{"blockdevices":[{"name":"/dev/sda","tran":"sata","type":"disk","model":"HD","children":[{"name":"/dev/sda1","type":"part","size":"1G"}]},
            {"name":"/dev/sdb","tran":"usb","type":"disk","model":"UDisk","children":[{"name":"/dev/sdb1","tran":null,"type":"part","size":"3.7G","fstype":"vfat","label":"STICK","mountpoint":null}]}]}"#;
        let p = usb_parts(j);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0][0], "/dev/sdb1");
        assert_eq!(p[0][3], "STICK");
        assert_eq!(p[0][5], "UDisk");
    }
}
