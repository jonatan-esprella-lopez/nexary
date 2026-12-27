#![forbid(unsafe_code)]

//! Parameterized, transactional SQLite storage with explicit schema migrations (NX-013, B04).

use crate::CoreError;
use nex_shield::FileGrant;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Parameterized, Shield-scoped SQLite key-value store backing `.nex` `db_put` / `db_get` (`capability fs`).
#[derive(Debug)]
pub struct SqliteKvStore {
    conn: Connection,
}

impl SqliteKvStore {
    pub fn open_in_memory() -> Result<Self, CoreError> {
        let conn = Connection::open_in_memory().map_err(|e| CoreError::Storage(e.to_string()))?;
        let mut s = Self { conn };
        s.init_schema()?;
        Ok(s)
    }

    /// Opens a persistent SQLite database strictly inside a revocable Shield `FileGrant` sandbox.
    pub fn open_with_grant(grant: &FileGrant, rel_path: &Path) -> Result<Self, CoreError> {
        let safe_path = grant
            .resolve_relative(rel_path)
            .map_err(|e| CoreError::PermissionDenied(e.to_string()))?;
        if let Some(parent) = safe_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| CoreError::Io(e.to_string()))?;
        }
        let conn = Connection::open(safe_path).map_err(|e| CoreError::Storage(e.to_string()))?;
        let mut s = Self { conn };
        s.init_schema()?;
        Ok(s)
    }

    fn init_schema(&mut self) -> Result<(), CoreError> {
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS nex_kv (
                    k TEXT PRIMARY KEY,
                    v INTEGER NOT NULL
                );",
            )
            .map_err(|e| CoreError::Storage(e.to_string()))
    }

    pub fn put(&mut self, key: &str, value: i64) -> Result<(), CoreError> {
        self.conn
            .execute(
                "INSERT INTO nex_kv (k, v) VALUES (?1, ?2)
                 ON CONFLICT(k) DO UPDATE SET v = excluded.v",
                params![key, value],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn get(&self, key: &str) -> Result<Option<i64>, CoreError> {
        self.conn
            .query_row("SELECT v FROM nex_kv WHERE k = ?1", params![key], |r| {
                r.get(0)
            })
            .optional()
            .map_err(|e| CoreError::Storage(e.to_string()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InventoryItem {
    pub id: i64,
    pub sku: String,
    pub name: String,
    pub quantity: i64,
    pub unit_cents: i64,
}

#[derive(Debug)]
pub struct InventoryStore {
    conn: Connection,
}

impl InventoryStore {
    pub fn open_in_memory() -> Result<Self, CoreError> {
        let conn = Connection::open_in_memory().map_err(|e| CoreError::Storage(e.to_string()))?;
        let mut store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    pub fn open_file(path: &Path) -> Result<Self, CoreError> {
        let conn = Connection::open(path).map_err(|e| CoreError::Storage(e.to_string()))?;
        let mut store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&mut self) -> Result<(), CoreError> {
        let tx = self
            .conn
            .transaction()
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let version: i64 = tx
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        if version < 1 {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS inventory_items (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    sku TEXT NOT NULL UNIQUE,
                    name TEXT NOT NULL,
                    quantity INTEGER NOT NULL CHECK (quantity >= 0),
                    unit_cents INTEGER NOT NULL CHECK (unit_cents >= 0)
                );
                CREATE INDEX IF NOT EXISTS idx_inventory_name ON inventory_items(name);
                PRAGMA user_version = 1;",
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        }
        tx.commit().map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn schema_version(&self) -> Result<i64, CoreError> {
        self.conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|e| CoreError::Storage(e.to_string()))
    }

    pub fn insert_item(
        &mut self,
        sku: &str,
        name: &str,
        quantity: i64,
        unit_cents: i64,
    ) -> Result<i64, CoreError> {
        if sku.trim().is_empty() || name.trim().is_empty() || quantity < 0 || unit_cents < 0 {
            return Err(CoreError::InvalidInput(
                "sku/name no pueden estar vacíos y quantity/unit_cents >= 0".to_string(),
            ));
        }
        self.conn
            .execute(
                "INSERT INTO inventory_items (sku, name, quantity, unit_cents) VALUES (?1, ?2, ?3, ?4)",
                params![sku, name, quantity, unit_cents],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn insert_batch(
        &mut self,
        items: &[(String, String, i64, i64)],
    ) -> Result<usize, CoreError> {
        let tx = self
            .conn
            .transaction()
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO inventory_items (sku, name, quantity, unit_cents) VALUES (?1, ?2, ?3, ?4)",
                )
                .map_err(|e| CoreError::Storage(e.to_string()))?;
            for (sku, name, qty, cents) in items {
                stmt.execute(params![sku, name, qty, cents])
                    .map_err(|e| CoreError::Storage(e.to_string()))?;
            }
        }
        tx.commit().map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(items.len())
    }

    pub fn update_quantity(&mut self, sku: &str, delta: i64) -> Result<i64, CoreError> {
        let tx = self
            .conn
            .transaction()
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let current: i64 = tx
            .query_row(
                "SELECT quantity FROM inventory_items WHERE sku = ?1",
                params![sku],
                |r| r.get(0),
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let next = current
            .checked_add(delta)
            .ok_or_else(|| CoreError::InvalidInput("overflow en cantidad".to_string()))?;
        if next < 0 {
            return Err(CoreError::InvalidInput(
                "stock no puede ser negativo".to_string(),
            ));
        }
        tx.execute(
            "UPDATE inventory_items SET quantity = ?1 WHERE sku = ?2",
            params![next, sku],
        )
        .map_err(|e| CoreError::Storage(e.to_string()))?;
        tx.commit().map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(next)
    }

    pub fn delete_by_sku(&mut self, sku: &str) -> Result<usize, CoreError> {
        self.conn
            .execute("DELETE FROM inventory_items WHERE sku = ?1", params![sku])
            .map_err(|e| CoreError::Storage(e.to_string()))
    }

    pub fn search_paginated(
        &self,
        query: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<InventoryItem>, CoreError> {
        if !(1..=1000).contains(&limit) || offset < 0 {
            return Err(CoreError::InvalidInput(
                "limit debe estar en [1, 1000] y offset >= 0".to_string(),
            ));
        }
        let pattern = format!("%{query}%");
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT id, sku, name, quantity, unit_cents
                 FROM inventory_items
                 WHERE name LIKE ?1 OR sku LIKE ?1
                 ORDER BY id ASC
                 LIMIT ?2 OFFSET ?3",
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![pattern, limit, offset], |r| {
                Ok(InventoryItem {
                    id: r.get(0)?,
                    sku: r.get(1)?,
                    name: r.get(2)?,
                    quantity: r.get(3)?,
                    unit_cents: r.get(4)?,
                })
            })
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| CoreError::Storage(e.to_string()))?);
        }
        Ok(out)
    }

    pub fn count(&self) -> Result<i64, CoreError> {
        self.conn
            .query_row("SELECT COUNT(*) FROM inventory_items", [], |r| r.get(0))
            .map_err(|e| CoreError::Storage(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_crud_migrations_and_sql_injection_resistance() {
        let mut store = InventoryStore::open_in_memory().expect("open");
        assert_eq!(store.schema_version().expect("ver"), 1);

        store
            .insert_item("SKU-001", "Teclado Mecánico", 10, 8999)
            .expect("ins");
        assert_eq!(store.update_quantity("SKU-001", -3).expect("upd"), 7);
        assert!(store.update_quantity("SKU-001", -99).is_err());

        // Parameterized query resists SQL injection payloads
        let inj = store
            .search_paginated("' OR 1=1; DROP TABLE inventory_items; --", 10, 0)
            .expect("safe search");
        assert!(inj.is_empty());
        assert_eq!(store.count().expect("count intact"), 1);

        let found = store.search_paginated("Teclado", 10, 0).expect("found");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].quantity, 7);
    }

    #[test]
    fn sqlite_kv_store_persists_within_shield_grant_and_blocks_traversal() {
        use nex_shield::{AppManifest, CapabilityBroker};
        let m = AppManifest::parse_json(
            r#"{
              "schema_version": 1,
              "application": {"id": "org.example.kv", "version": "0.1.0"},
              "targets": ["windows"],
              "capabilities": {"filesystem": {"scope": "app_data"}},
              "plugins": {"default_policy": "deny", "allow": []},
              "resources": {"cache_budget_bytes": 1048576}
            }"#,
        )
        .expect("manifest");
        let root = std::env::temp_dir().join("nexary_kv_test_sandbox");
        let _ = std::fs::create_dir_all(&root);
        let grant = CapabilityBroker::new(m)
            .expect("broker")
            .grant_filesystem(root.clone())
            .expect("grant");

        // Blocks path traversal before opening SQLite
        assert!(matches!(
            SqliteKvStore::open_with_grant(&grant, Path::new("../escape.db")),
            Err(CoreError::PermissionDenied(_))
        ));

        // Persists key/value across reopen
        let rel = Path::new("state.db");
        {
            let mut kv = SqliteKvStore::open_with_grant(&grant, rel).expect("open kv");
            kv.put("visits", 41).expect("put");
            kv.put("visits", 42).expect("upsert");
        }
        {
            let kv = SqliteKvStore::open_with_grant(&grant, rel).expect("reopen kv");
            assert_eq!(kv.get("visits").expect("get"), Some(42));
            assert_eq!(kv.get("missing").expect("get missing"), None);
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
