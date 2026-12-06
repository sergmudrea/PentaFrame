use anyhow::Result;
use pf_proto::{ControlState, HostRole, HostView, NodeInfo, NodeStatus, Passport, VmReport};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

pub struct Db {
    conn: Connection,
}

/// One node as stored. Also the unit of the replicated state snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeRow {
    pub node_id: String,
    pub machine_id: String,
    pub name: String,
    pub status: NodeStatus,
    pub role: Option<String>,
    pub address: Option<String>,
    pub node_key_hash: Option<String>,
    pub last_seen: Option<u64>,
    pub load1: Option<f64>,
    pub mem_available_mb: Option<u64>,
    /// Admin wants this node to be a control node.
    #[serde(default)]
    pub control_desired: bool,
    /// Node reports it is a control node.
    #[serde(default)]
    pub control_actual: bool,
    /// Source IP of the latest heartbeat.
    pub last_ip: Option<String>,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub temp_c: Option<f64>,
    /// Admin asked to power it off; delivered with the next heartbeat.
    #[serde(default)]
    pub power_off_requested: bool,
    #[serde(default)]
    pub asleep: bool,
    /// Wipe and install again on the next network boot.
    #[serde(default)]
    pub reinstall_requested: bool,
    pub passport: Passport,
    /// Windows/macOS/FreeBSD computers: role chosen in the panel and their VM.
    #[serde(default)]
    pub host: Option<HostState>,
    /// A host's VM node: node id of the host it runs on.
    #[serde(default)]
    pub parent: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HostState {
    pub role: HostRole,
    pub vm: Option<VmReport>,
    pub vm_mac: String,
}

impl NodeRow {
    pub fn control(&self) -> ControlState {
        ControlState::from_flags(self.control_desired, self.control_actual)
    }

    pub fn info(&self) -> NodeInfo {
        NodeInfo {
            node_id: self.node_id.clone(),
            name: self.name.clone(),
            status: self.status,
            role: self.role.clone(),
            address: self.address.clone(),
            last_seen: self.last_seen,
            load1: self.load1,
            mem_available_mb: self.mem_available_mb,
            control: self.control(),
            temp_c: self.temp_c,
            asleep: self.asleep,
            passport: self.passport.clone(),
            host: self.host.as_ref().map(|h| HostView {
                role: h.role,
                vm: h.vm.clone(),
                vm_mac: h.vm_mac.clone(),
                vm_node: None,
            }),
            parent: None,
            ip: self.last_ip.clone(),
            usb_shared: vec![],
        }
    }
}

/// Node list for the panel: hosts know their VM node, VM nodes their host.
pub fn infos(rows: &[NodeRow], usb: &[crate::settings::UsbShare]) -> Vec<NodeInfo> {
    let name_of = |id: &str| rows.iter().find(|n| n.node_id == id).map(|n| n.name.clone());
    rows.iter()
        .map(|n| {
            let mut i = n.info();
            i.usb_shared = usb.iter().filter(|u| u.node_id == n.node_id).map(|u| u.busid.clone()).collect();
            i.parent = n.parent.as_deref().and_then(name_of);
            if let Some(h) = i.host.as_mut() {
                h.vm_node = rows
                    .iter()
                    .find(|c| c.parent.as_deref() == Some(&n.node_id) && c.status != NodeStatus::Retired)
                    .map(|c| c.name.clone());
            }
            i
        })
        .collect()
}

const COLS: &str = "node_id, machine_id, name, status, role, address, node_key_hash, last_seen, \
                    passport, load1, mem_available_mb, control_desired, control_actual, last_ip, \
                    created_at, temp_c, power_off_requested, asleep, reinstall_requested, host, parent";

const INSERT: &str = "INSERT INTO nodes (node_id, machine_id, name, status, role, address, node_key_hash,
                        last_seen, passport, load1, mem_available_mb, control_desired,
                        control_actual, last_ip, created_at, temp_c, power_off_requested, asleep,
                        reinstall_requested, host, parent)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21)";

fn row_to_node(r: &rusqlite::Row) -> rusqlite::Result<NodeRow> {
    let status: String = r.get(3)?;
    let passport: String = r.get(8)?;
    Ok(NodeRow {
        node_id: r.get(0)?,
        machine_id: r.get(1)?,
        name: r.get(2)?,
        status: NodeStatus::parse(&status).unwrap_or(NodeStatus::Pending),
        role: r.get(4)?,
        address: r.get(5)?,
        node_key_hash: r.get(6)?,
        last_seen: r.get::<_, Option<i64>>(7)?.map(|v| v as u64),
        passport: serde_json::from_str(&passport).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(8, rusqlite::types::Type::Text, Box::new(e))
        })?,
        load1: r.get(9)?,
        mem_available_mb: r.get::<_, Option<i64>>(10)?.map(|v| v as u64),
        control_desired: r.get::<_, i64>(11)? != 0,
        control_actual: r.get::<_, i64>(12)? != 0,
        last_ip: r.get(13)?,
        created_at: r.get::<_, i64>(14)? as u64,
        temp_c: r.get(15)?,
        power_off_requested: r.get::<_, i64>(16)? != 0,
        asleep: r.get::<_, i64>(17)? != 0,
        reinstall_requested: r.get::<_, i64>(18)? != 0,
        host: r.get::<_, Option<String>>(19)?.and_then(|j| serde_json::from_str(&j).ok()),
        parent: r.get(20)?,
    })
}

fn insert_row(conn: &Connection, n: &NodeRow) -> Result<()> {
    conn.execute(
        INSERT,
        params![
            n.node_id,
            n.machine_id,
            n.name,
            n.status.as_str(),
            n.role,
            n.address,
            n.node_key_hash,
            n.last_seen.map(|v| v as i64),
            serde_json::to_string(&n.passport)?,
            n.load1,
            n.mem_available_mb.map(|v| v as i64),
            n.control_desired as i64,
            n.control_actual as i64,
            n.last_ip,
            n.created_at as i64,
            n.temp_c,
            n.power_off_requested as i64,
            n.asleep as i64,
            n.reinstall_requested as i64,
            n.host.as_ref().map(|h| serde_json::to_string(h)).transpose()?,
            n.parent
        ],
    )?;
    Ok(())
}

impl Db {
    pub fn open(path: &str) -> Result<Self> {
        if let Some(dir) = std::path::Path::new(path).parent() {
            if !dir.as_os_str().is_empty() {
                std::fs::create_dir_all(dir)?;
            }
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA foreign_keys=ON;
             CREATE TABLE IF NOT EXISTS nodes (
                 node_id       TEXT PRIMARY KEY,
                 machine_id    TEXT NOT NULL UNIQUE,
                 name          TEXT NOT NULL,
                 status        TEXT NOT NULL,
                 role          TEXT,
                 address       TEXT,
                 node_key_hash TEXT,
                 last_seen     INTEGER,
                 passport      TEXT NOT NULL,
                 created_at    INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS settings (
                 key   TEXT PRIMARY KEY,
                 value TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS pxe_installed (
                 mac          TEXT PRIMARY KEY,
                 installed_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS brain_tasks (
                 id         TEXT PRIMARY KEY,
                 created_at INTEGER NOT NULL,
                 data       TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS tickets (
                 ticket_hash TEXT PRIMARY KEY,
                 node_id     TEXT NOT NULL REFERENCES nodes(node_id) ON DELETE CASCADE,
                 expires_at  INTEGER NOT NULL,
                 used        INTEGER NOT NULL DEFAULT 0
             );",
        )?;
        // Columns added after the first version; "duplicate column" errors are expected.
        for col in [
            "load1 REAL",
            "mem_available_mb INTEGER",
            "control_desired INTEGER NOT NULL DEFAULT 0",
            "control_actual INTEGER NOT NULL DEFAULT 0",
            "last_ip TEXT",
            "temp_c REAL",
            "power_off_requested INTEGER NOT NULL DEFAULT 0",
            "asleep INTEGER NOT NULL DEFAULT 0",
            "reinstall_requested INTEGER NOT NULL DEFAULT 0",
            "host TEXT",
            "parent TEXT",
        ] {
            let _ = conn.execute(&format!("ALTER TABLE nodes ADD COLUMN {col}"), []);
        }
        Ok(Self { conn })
    }

    pub fn by_machine(&self, machine_id: &str) -> Result<Option<NodeRow>> {
        Ok(self
            .conn
            .query_row(&format!("SELECT {COLS} FROM nodes WHERE machine_id = ?1"), params![machine_id], row_to_node)
            .optional()?)
    }

    pub fn by_id(&self, node_id: &str) -> Result<Option<NodeRow>> {
        Ok(self
            .conn
            .query_row(&format!("SELECT {COLS} FROM nodes WHERE node_id = ?1"), params![node_id], row_to_node)
            .optional()?)
    }

    pub fn list(&self) -> Result<Vec<NodeRow>> {
        let mut st = self.conn.prepare(&format!("SELECT {COLS} FROM nodes ORDER BY created_at"))?;
        let rows = st.query_map([], row_to_node)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn insert(&self, n: &NodeRow) -> Result<()> {
        insert_row(&self.conn, n)
    }

    /// Replace the node table with a snapshot (used when this registry becomes leader).
    /// Tickets are short-lived and not replicated: nodes simply ask for a new one.
    pub fn restore(&mut self, rows: &[NodeRow]) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM tickets", [])?;
        tx.execute("DELETE FROM nodes", [])?;
        for n in rows {
            insert_row(&tx, n)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn update_passport(&self, node_id: &str, p: &Passport) -> Result<()> {
        self.conn.execute(
            "UPDATE nodes SET passport = ?2 WHERE node_id = ?1",
            params![node_id, serde_json::to_string(p)?],
        )?;
        Ok(())
    }

    pub fn set_host(&self, node_id: &str, h: &HostState) -> Result<()> {
        self.conn.execute(
            "UPDATE nodes SET host = ?2 WHERE node_id = ?1",
            params![node_id, serde_json::to_string(h)?],
        )?;
        Ok(())
    }

    pub fn set_parent(&self, node_id: &str, parent: &str) -> Result<()> {
        self.conn.execute("UPDATE nodes SET parent = ?2 WHERE node_id = ?1", params![node_id, parent])?;
        Ok(())
    }

    /// The VM node of a host, if it has joined.
    pub fn child_of(&self, host_id: &str) -> Result<Option<NodeRow>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLS} FROM nodes WHERE parent = ?1 AND status != 'retired' ORDER BY created_at DESC LIMIT 1"),
                params![host_id],
                row_to_node,
            )
            .optional()?)
    }

    /// Drained without a power-off of its own (its host goes to sleep): uncordon on return.
    pub fn mark_asleep(&self, node_id: &str) -> Result<()> {
        self.conn.execute("UPDATE nodes SET asleep = 1 WHERE node_id = ?1", params![node_id])?;
        Ok(())
    }

    pub fn set_status(&self, node_id: &str, s: NodeStatus) -> Result<bool> {
        Ok(self.conn.execute("UPDATE nodes SET status = ?2 WHERE node_id = ?1", params![node_id, s.as_str()])? > 0)
    }

    pub fn set_control_desired(&self, node_id: &str, want: bool) -> Result<bool> {
        Ok(self.conn.execute(
            "UPDATE nodes SET control_desired = ?2 WHERE node_id = ?1",
            params![node_id, want as i64],
        )? > 0)
    }

    pub fn activate(&self, node_id: &str, role: &str, address: Option<&str>, key_hash: &str, now: u64) -> Result<()> {
        self.conn.execute(
            "UPDATE nodes SET status = 'active', role = ?2, address = ?3,
                    node_key_hash = ?4, last_seen = ?5 WHERE node_id = ?1",
            params![node_id, role, address, key_hash, now as i64],
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn touch(
        &self,
        node_id: &str,
        now: u64,
        load1: f64,
        mem_mb: u64,
        control: bool,
        ip: &str,
        temp_c: Option<f64>,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE nodes SET last_seen = ?2, load1 = ?3, mem_available_mb = ?4,
                    control_actual = ?5, last_ip = ?6, temp_c = ?7, asleep = 0,
                    status = CASE WHEN status = 'offline' THEN 'active' ELSE status END
             WHERE node_id = ?1",
            params![node_id, now as i64, load1, mem_mb as i64, control as i64, ip, temp_c],
        )?;
        Ok(())
    }

    pub fn brain_save(&self, t: &crate::brain::Task) -> Result<()> {
        self.conn.execute(
            "INSERT INTO brain_tasks (id, created_at, data) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET data = ?3",
            params![t.id, t.created_at as i64, serde_json::to_string(t)?],
        )?;
        Ok(())
    }

    pub fn brain_get(&self, id: &str) -> Result<Option<crate::brain::Task>> {
        let d: Option<String> = self
            .conn
            .query_row("SELECT data FROM brain_tasks WHERE id = ?1", params![id], |r| r.get(0))
            .optional()?;
        Ok(d.and_then(|d| serde_json::from_str(&d).ok()))
    }

    pub fn brain_list(&self, limit: u32) -> Result<Vec<crate::brain::Task>> {
        let mut st = self.conn.prepare("SELECT data FROM brain_tasks ORDER BY created_at DESC LIMIT ?1")?;
        let rows = st.query_map(params![limit], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.iter().filter_map(|d| serde_json::from_str(d).ok()).collect())
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0))
            .optional()?)
    }

    pub fn put_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2",
            params![key, value],
        )?;
        Ok(())
    }

    /// Bridges the gap between "installed to disk" and the node's first heartbeat from disk.
    pub fn mark_installed(&self, mac: &str, now: u64) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO pxe_installed (mac, installed_at) VALUES (?1, ?2)",
            params![mac, now as i64],
        )?;
        Ok(())
    }

    pub fn is_mac_installed(&self, mac: &str) -> Result<bool> {
        Ok(self
            .conn
            .query_row("SELECT 1 FROM pxe_installed WHERE mac = ?1", params![mac], |_| Ok(()))
            .optional()?
            .is_some())
    }

    pub fn forget_installed(&self, macs: &[String]) -> Result<()> {
        for m in macs {
            self.conn.execute("DELETE FROM pxe_installed WHERE mac = ?1", params![m])?;
        }
        Ok(())
    }

    pub fn set_reinstall(&self, node_id: &str, want: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE nodes SET reinstall_requested = ?2 WHERE node_id = ?1",
            params![node_id, want as i64],
        )?;
        Ok(())
    }

    pub fn request_power_off(&self, node_id: &str) -> Result<bool> {
        Ok(self.conn.execute("UPDATE nodes SET power_off_requested = 1 WHERE node_id = ?1", params![node_id])? > 0)
    }

    /// Power-off was handed to the node: it is now going to sleep.
    pub fn power_off_sent(&self, node_id: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE nodes SET power_off_requested = 0, asleep = 1 WHERE node_id = ?1",
            params![node_id],
        )?;
        Ok(())
    }

    /// Active nodes silent since before `cutoff` become offline. Returns how many.
    pub fn mark_offline(&self, cutoff: u64) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE nodes SET status = 'offline'
             WHERE status = 'active' AND (last_seen IS NULL OR last_seen < ?1)",
            params![cutoff as i64],
        )?)
    }

    pub fn used_addresses(&self) -> Result<Vec<String>> {
        let mut st = self
            .conn
            .prepare("SELECT address FROM nodes WHERE address IS NOT NULL AND status != 'retired'")?;
        let v = st.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn add_ticket(&self, hash: &str, node_id: &str, expires_at: u64) -> Result<()> {
        // One live ticket per node: drop older unused ones.
        self.conn.execute("DELETE FROM tickets WHERE node_id = ?1", params![node_id])?;
        self.conn.execute(
            "INSERT INTO tickets (ticket_hash, node_id, expires_at) VALUES (?1, ?2, ?3)",
            params![hash, node_id, expires_at as i64],
        )?;
        Ok(())
    }

    /// Atomically consume a ticket. True only if it existed, matched the node,
    /// was unused and not expired.
    pub fn consume_ticket(&self, hash: &str, node_id: &str, now: u64) -> Result<bool> {
        Ok(self.conn.execute(
            "UPDATE tickets SET used = 1
             WHERE ticket_hash = ?1 AND node_id = ?2 AND used = 0 AND expires_at >= ?3",
            params![hash, node_id, now as i64],
        )? == 1)
    }
}
