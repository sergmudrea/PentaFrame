//! Network boot decisions: for every machine that boots over the network, iPXE
//! asks the registry what to do with it.
//!
//! * unknown machine, or reinstall requested -> boot the installer (live image
//!   with `pf.install=disk`), which writes Debian to the disk and reboots;
//! * installed machine -> boot from its own disk.
//!
//! When unsure (no leader, database error) the answer is always "boot from
//! disk": a wrong "install" could wipe a machine, a wrong "local" cannot.

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct PxeConfig {
    /// Plain-HTTP listener for iPXE (it carries no secrets), e.g. "0.0.0.0:8081".
    pub listen: String,
    /// Where vmlinuz, initrd.img and filesystem.squashfs are served (nginx from setup-pxe.sh).
    pub image_url: String,
    /// Registry URL nodes use (https), passed on the kernel command line.
    pub registry_url: String,
    /// This listener as nodes see it, e.g. "http://10.77.0.1:8081".
    pub pxe_url: String,
    /// "disk" (default): install Debian on the node's disk. "ram": run from memory every boot.
    #[serde(default = "default_mode")]
    pub mode: String,
    /// Allow the installer to wipe a disk that holds something else (old Windows etc.).
    #[serde(default)]
    pub wipe_foreign_disks: bool,
    #[serde(default)]
    pub extra_cmdline: String,
}

fn default_mode() -> String {
    "disk".into()
}

/// iPXE prints the MAC as 52-54-00-12-34-56; the passport stores 52:54:00:12:34:56.
pub fn normalize_mac(m: &str) -> Option<String> {
    let parts: Vec<String> = m.split([':', '-']).map(|p| p.to_ascii_lowercase()).collect();
    let ok = parts.len() == 6 && parts.iter().all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit()));
    ok.then(|| parts.join(":"))
}

pub fn local_boot_script() -> String {
    "#!ipxe\n\
     echo PENTAFRAME: booting from the local disk\n\
     iseq ${platform} efi && exit 0 ||\n\
     sanboot --no-describe --drive 0x80 || exit 0\n"
        .to_string()
}

pub fn live_script(cfg: &PxeConfig, install: bool) -> String {
    let img = cfg.image_url.trim_end_matches('/');
    let mut args = format!(
        "boot=live fetch={img}/filesystem.squashfs ip=dhcp pf.registry={} pf.pxe={} console=ttyS0,115200 console=tty0",
        cfg.registry_url,
        cfg.pxe_url.trim_end_matches('/')
    );
    if install {
        args.push_str(" pf.install=disk");
        if cfg.wipe_foreign_disks {
            args.push_str(" pf.disk=wipe");
        }
    } else {
        args.push_str(" pf.disk=auto");
    }
    if !cfg.extra_cmdline.is_empty() {
        args.push(' ');
        args.push_str(&cfg.extra_cmdline);
    }
    let what = if install { "installing Debian to the disk" } else { "running from memory" };
    format!(
        "#!ipxe\necho PENTAFRAME: {what}\nkernel {img}/vmlinuz {args} || goto failed\ninitrd {img}/initrd.img || goto failed\nboot\n:failed\necho Boot failed, retrying in 10 s\nsleep 10\nreboot\n"
    )
}

/// Other systems a farm computer can be reinstalled with over the network: (key, name for people).
/// Their installers ask their own questions on the computer's screen: someone is at it.
pub const OTHER_SYSTEMS: &[(&str, &str)] = &[
    ("debian", "Debian 13 (its own installer)"),
    ("kali", "Kali Linux (its own installer)"),
    ("netboot", "netboot.xyz: a menu of dozens of systems (Ubuntu, Fedora, Arch, Rocky, …)"),
];

/// iPXE for another system's network installer, once.
pub fn other_system_script(system: &str) -> Option<String> {
    let (what, body) = match system {
        "debian" => (
            "Debian 13 installer",
            "kernel http://deb.debian.org/debian/dists/trixie/main/installer-amd64/current/images/netboot/debian-installer/amd64/linux || goto failed\n\
             initrd http://deb.debian.org/debian/dists/trixie/main/installer-amd64/current/images/netboot/debian-installer/amd64/initrd.gz || goto failed\nboot",
        ),
        "kali" => (
            "Kali Linux installer",
            "kernel http://http.kali.org/kali/dists/kali-rolling/main/installer-amd64/current/images/netboot/debian-installer/amd64/linux || goto failed\n\
             initrd http://http.kali.org/kali/dists/kali-rolling/main/installer-amd64/current/images/netboot/debian-installer/amd64/initrd.gz || goto failed\nboot",
        ),
        "netboot" => ("netboot.xyz menu", "chain --autofree https://boot.netboot.xyz || chain --autofree http://boot.netboot.xyz || goto failed"),
        _ => return None,
    };
    Some(format!(
        "#!ipxe\necho PENTAFRAME: this computer leaves the farm: {what} (from the internet)\n{body}\n:failed\necho Could not load the installer (no internet?), booting from the local disk in 10 s\nsleep 10\niseq ${{platform}} efi && exit 0 ||\nsanboot --no-describe --drive 0x80 || exit 0\n"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_forms() {
        assert_eq!(normalize_mac("52-54-00-AB-cd-01").as_deref(), Some("52:54:00:ab:cd:01"));
        assert_eq!(normalize_mac("52:54:00:ab:cd:01").as_deref(), Some("52:54:00:ab:cd:01"));
        assert!(normalize_mac("not-a-mac").is_none());
        assert!(normalize_mac("52-54-00-ab-cd").is_none());
    }

    #[test]
    fn other_systems() {
        for (k, _) in OTHER_SYSTEMS {
            let s = other_system_script(k).unwrap();
            assert!(s.starts_with("#!ipxe") && s.contains("leaves the farm") && s.contains("sanboot"), "{k}");
        }
        assert!(other_system_script("debian").unwrap().contains("trixie/main/installer-amd64"));
        assert!(other_system_script("windows").is_none());
    }

    #[test]
    fn scripts() {
        let c = PxeConfig {
            listen: "0.0.0.0:8081".into(),
            image_url: "http://10.77.0.1:8080/".into(),
            registry_url: "https://10.77.0.1:7700".into(),
            pxe_url: "http://10.77.0.1:8081".into(),
            mode: "disk".into(),
            wipe_foreign_disks: false,
            extra_cmdline: String::new(),
        };
        let s = live_script(&c, true);
        assert!(s.contains("fetch=http://10.77.0.1:8080/filesystem.squashfs"));
        assert!(s.contains("pf.install=disk") && !s.contains("pf.disk=wipe"));
        assert!(local_boot_script().contains("sanboot"));
    }
}
