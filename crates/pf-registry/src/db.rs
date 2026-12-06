use anyhow::Result;
use pf_proto::{NodeInfo, NodeStatus, Passport};
use rusqlite::{params, Connection, OptionalExtension};

pub struct Db {
    conn: Connection,
}

#[derive(Debug, Clone)]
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
    pub passport: Passport,
}

impl NodeRow {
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
            passport: self.passport.clone(),
        }
    }
}

const COLS: &str = "node_id, machine_id, name, status, role, address, node_key_hash, last_seen, \
                    passport, load1, mem_available_mb";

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
        load1: r.get(9)?,
        mem_available_mb: r.get::<_, Option<i64>>(10)?.map(|v| v as u64),
        passport: serde_json::from_str(&passport).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(8, rusqlite::types::Type::Text, Box::new(e))
        })?,
    })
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
                 created_at    INTEGER NOT NULL,
                 load1         REAL,
                 mem_available_mb INTEGER
             );
             CREATE TABLE IF NOT EXISTS tickets (
                 ticket_hash TEXT PRIMARY KEY,
                 node_id     TEXT NOT NULL REFERENCES nodes(node_id),
                 expires_at  INTEGER NOT NULL,
                 used        INTEGER NOT NULL DEFAULT 0
             );",
        )?;
        // Upgrade databases created before heartbeat stats existed.
        for col in ["load1 REAL", "mem_available_mb INTEGER"] {
            let _ = conn.execute(&format!("ALTER TABLE nodes ADD COLUMN {col}"), []);
        }
        Ok(Self { conn })
    }

    pub fn by_machine(&self, machine_id: &str) -> Result<Option<NodeRow>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLS} FROM nodes WHERE machine_id = ?1"),
                params![machine_id],
                row_to_node,
            )
            .optional()?)
    }

    pub fn by_id(&self, node_id: &str) -> Result<Option<NodeRow>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLS} FROM nodes WHERE node_id = ?1"),
                params![node_id],
                row_to_node,
            )
            .optional()?)
    }

    pub fn list(&self) -> Result<Vec<NodeRow>> {
        let mut st = self.conn.prepare(&format!("SELECT {COLS} FROM nodes ORDER BY created_at"))?;
        let rows = st.query_map([], row_to_node)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn insert(&self, n: &NodeRow, now: u64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO nodes (node_id, machine_id, name, status, passport, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                n.node_id,
                n.machine_id,
                n.name,
                n.status.as_str(),
                serde_json::to_string(&n.passport)?,
                now as i64
            ],
        )?;
        Ok(())
    }

    pub fn update_passport(&self, node_id: &str, p: &Passport) -> Result<()> {
        self.conn.execute(
            "UPDATE nodes SET passport = ?2 WHERE node_id = ?1",
            params![node_id, serde_json::to_string(p)?],
        )?;
        Ok(())
    }

    pub fn set_status(&self, node_id: &str, s: NodeStatus) -> Result<bool> {
        Ok(self.conn.execute(
            "UPDATE nodes SET status = ?2 WHERE node_id = ?1",
            params![node_id, s.as_str()],
        )? > 0)
    }

    pub fn activate(
        &self,
        node_id: &str,
        role: &str,
        address: Option<&str>,
        key_hash: &str,
        now: u64,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE nodes SET status = 'active', role = ?2, address = ?3,
                    node_key_hash = ?4, last_seen = ?5 WHERE node_id = ?1",
            params![node_id, role, address, key_hash, now as i64],
        )?;
        Ok(())
    }

    pub fn touch(&self, node_id: &str, now: u64, load1: f64, mem_mb: u64) -> Result<()> {
        self.conn.execute(
            "UPDATE nodes SET last_seen = ?2, load1 = ?3, mem_available_mb = ?4,
                    status = CASE WHEN status = 'offline' THEN 'active' ELSE status END
             WHERE node_id = ?1",
            params![node_id, now as i64, load1, mem_mb as i64],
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
