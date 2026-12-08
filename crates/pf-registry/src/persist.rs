//! Sign-ins that outlive a restart (an update restarts the farm): the hashes of open sessions
//! and the last 2FA code step used, kept next to the database (mode 0600). Never the session
//! tokens themselves: a copy of the file opens nothing. Saved every few seconds when changed.

use crate::*;

static DIR: std::sync::OnceLock<(std::path::PathBuf, String)> = std::sync::OnceLock::new();

/// Where the files go: next to the database, named after it (two farms on one disk in tests).
pub fn init(db_path: &str) {
    let p = std::path::Path::new(db_path);
    let dir = p.parent().unwrap_or(std::path::Path::new(".")).to_path_buf();
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "registry".into());
    let _ = DIR.set((dir, stem));
}

fn path(name: &str) -> Option<std::path::PathBuf> {
    DIR.get().map(|(d, s)| d.join(format!("{s}-{name}.json")))
}

pub fn load<T: serde::de::DeserializeOwned + Default>(name: &str) -> T {
    path(name).and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn save(name: &str, body: &str) {
    let Some(p) = path(name) else { return };
    let tmp = p.with_extension("tmp");
    if std::fs::write(&tmp, body).is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        let _ = std::fs::rename(&tmp, &p);
    }
}

/// Puts the saved sign-ins back, then keeps the files up to date.
pub async fn keeper(st: Shared) {
    let mut last: [String; 3] = Default::default();
    loop {
        let now_json = [st.sessions.saved(), crate::accounts::saved(), crate::family::saved()];
        for (i, name) in ["sessions-owner", "sessions-accounts", "sessions-family"].iter().enumerate() {
            if now_json[i] != last[i] {
                save(name, &now_json[i]);
                last[i] = now_json[i].clone();
            }
        }
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    }
}

/// What is kept of a session store: session hash -> (who, expiry), and the last code step.
#[derive(Serialize, Deserialize, Default)]
pub struct Kept {
    #[serde(default)]
    pub sessions: std::collections::HashMap<String, (String, u64)>,
    #[serde(default)]
    pub last_step: std::collections::HashMap<String, u64>,
}

use serde::{Deserialize, Serialize};
