//! The build's version: <major.minor from Cargo.toml>.<commits since that version began>,
//! so every change, however small, gets a new number, plus the commit it was built from.
//! 0.5.0 = commit 123 of the repository ("half the way"); bump major.minor in Cargo.toml and
//! BASE below together for the next step. Shown by /version, the panel and the
//! release; PF_VERSION / PF_COMMIT override it (a build without git).
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let o = Command::new("git").args(args).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|s| !s.is_empty())
}

/// Commits in the repository when the current major.minor (0.5) began.
const BASE: u64 = 123;

fn main() {
    for f in ["../../.git/HEAD", "../../.git/logs/HEAD", "../../.git/refs/heads"] {
        if std::path::Path::new(f).exists() {
            println!("cargo:rerun-if-changed={f}");
        }
    }
    println!("cargo:rerun-if-env-changed=PF_VERSION");
    println!("cargo:rerun-if-env-changed=PF_COMMIT");
    let base = env!("CARGO_PKG_VERSION").rsplitn(2, '.').last().unwrap_or("0.1").to_string();
    let version = std::env::var("PF_VERSION").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| match git(&["rev-list", "--count", "HEAD"]) {
        Some(n) => format!("{base}.{}", n.parse::<u64>().unwrap_or(BASE).saturating_sub(BASE)),
        None => format!("{base}.0-dev"),
    });
    let commit =
        std::env::var("PF_COMMIT").ok().filter(|v| !v.is_empty()).or_else(|| git(&["rev-parse", "--short=7", "HEAD"])).unwrap_or_else(|| "unknown".into());
    println!("cargo:rustc-env=PF_VERSION={version}");
    println!("cargo:rustc-env=PF_COMMIT={commit}");
}
