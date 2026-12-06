use crate::config::Rule;
use pf_proto::Passport;
use std::collections::BTreeMap;

pub const DEFAULT_ROLE: &str = "compute";

/// First matching rule wins, like files in /etc/udev/rules.d read in order.
pub fn role_for(passport: &Passport, rules: &[Rule]) -> String {
    for r in rules {
        let m = &r.matcher;
        let ok = m.min_ram_gb.map_or(true, |v| passport.ram_gb() >= v)
            && m.min_disk_gb.map_or(true, |v| passport.disk_total_gb() >= v)
            && m.min_cpu_threads.map_or(true, |v| passport.cpu_threads >= v)
            && m.model_contains.as_ref().map_or(true, |s| {
                passport.model.to_lowercase().contains(&s.to_lowercase())
            })
            && m.has_hdd.map_or(true, |want| passport.disks.iter().any(|d| d.rotational) == want);
        if ok {
            tracing::debug!(rule = %r.name, role = %r.role, "rule matched");
            return r.role.clone();
        }
    }
    DEFAULT_ROLE.to_string()
}

/// Kubernetes label values: max 63 chars of [A-Za-z0-9._-], alphanumeric at both ends.
pub fn label_value(s: &str) -> String {
    let v: String = s
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' { c } else { '-' })
        .collect();
    let v: String = v.chars().take(63).collect();
    v.trim_matches(|c: char| !c.is_ascii_alphanumeric()).to_string()
}

pub fn labels_for(passport: &Passport, role: &str) -> BTreeMap<String, String> {
    let mut l = BTreeMap::new();
    l.insert("pf/role".into(), label_value(role));
    l.insert("pf/cpu-threads".into(), passport.cpu_threads.to_string());
    l.insert("pf/ram-gb".into(), passport.ram_gb().to_string());
    l.insert("pf/disk-gb".into(), passport.disk_total_gb().to_string());
    let model = label_value(&passport.model);
    if !model.is_empty() && model != "unknown" {
        l.insert("pf/model".into(), model);
    }
    l
}

/// Hostname: "<prefix>-<model>-<short id>", RFC 1123, max 63 chars.
pub fn hostname_for(prefix: &str, passport: &Passport, node_id: &str) -> String {
    let model: String = passport
        .model
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let model = model
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let short = &node_id[..node_id.len().min(6)];
    let mut h = if model.is_empty() || model == "unknown" {
        format!("{prefix}-{short}")
    } else {
        format!("{prefix}-{model}-{short}")
    };
    if h.len() > 63 {
        let keep = 63 - short.len() - 1;
        h = format!("{}-{short}", h[..keep].trim_end_matches('-'));
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Match, Rule};
    use pf_proto::{Disk, Passport};

    fn m600() -> Passport {
        Passport {
            machine_id: "abc".into(),
            vendor: "LENOVO".into(),
            model: "ThinkCentre M600".into(),
            cpu_model: "Intel(R) Pentium(R) CPU J3710".into(),
            cpu_threads: 4,
            ram_mb: 7900,
            disks: vec![Disk { name: "sda".into(), size_gb: 128, rotational: false }],
            nics: vec![],
            agent_version: "0.1.0".into(),
            public_key: None,
            installed: false,
            os: "linux".into(),
            os_version: String::new(),
            vm_backend: None,
            usb: vec![],
        }
    }

    #[test]
    fn hostname_is_clean() {
        assert_eq!(hostname_for("pf", &m600(), "a1b2c3d4e5"), "pf-thinkcentre-m600-a1b2c3");
    }

    #[test]
    fn first_rule_wins_else_default() {
        let rules = vec![
            Rule {
                name: "storage".into(),
                role: "storage".into(),
                matcher: Match { min_disk_gb: Some(1000), ..Default::default() },
            },
            Rule {
                name: "m600".into(),
                role: "edge".into(),
                matcher: Match { model_contains: Some("m600".into()), ..Default::default() },
            },
        ];
        assert_eq!(role_for(&m600(), &rules), "edge");
        assert_eq!(role_for(&m600(), &[]), DEFAULT_ROLE);
    }

    #[test]
    fn labels_have_resources() {
        let l = labels_for(&m600(), "compute");
        assert_eq!(l["pf/ram-gb"], "8");
        assert_eq!(l["pf/cpu-threads"], "4");
        assert_eq!(l["pf/model"], "ThinkCentre-M600");
    }
}
