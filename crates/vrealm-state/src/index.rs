//! Derived SQLite index. Safe to delete; rebuild it from `state/`.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use crate::error::index_error;
use crate::{StateBackend, StateError};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS resources (
    fqn TEXT PRIMARY KEY,
    resource_type TEXT NOT NULL,
    serial INTEGER NOT NULL,
    input_hash TEXT NOT NULL,
    etag TEXT NOT NULL,
    observed_at TEXT NOT NULL,
    file_path TEXT NOT NULL
);
";

/// One row in `.vrealm/index.sqlite`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedResource {
    /// Fully-qualified resource name.
    pub fqn: String,
    /// Provider type.
    pub resource_type: String,
    /// Persisted serial.
    pub serial: u64,
    /// `blake3:` input hash.
    pub input_hash: String,
    /// Provider concurrency token.
    pub etag: String,
    /// Observation timestamp stored on the resource document.
    pub observed_at: String,
    /// Path of the resource file relative to the backend root.
    pub file_path: String,
}

/// A rebuildable index over resource metadata.
pub struct ResourceIndex {
    conn: Connection,
}

impl std::fmt::Debug for ResourceIndex {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ResourceIndex")
    }
}

impl ResourceIndex {
    /// Opens or creates `path`, usually `<root>/.vrealm/index.sqlite`.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::Index`] when SQLite cannot open the file or apply
    /// the schema. The error does not include the path.
    pub fn open(path: &Path) -> Result<Self, StateError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(crate::error::io_error)?;
        }
        let conn = Connection::open(path).map_err(index_error)?;
        conn.execute_batch(SCHEMA).map_err(index_error)?;
        let _ = conn.pragma_update(None, "journal_mode", "WAL");
        Ok(Self { conn })
    }

    /// Replaces the index with the resources currently stored in `backend`.
    ///
    /// # Errors
    ///
    /// Returns [`StateError`] when a resource document is missing required
    /// metadata or SQLite rejects the write.
    pub fn rebuild_from_backend(
        &mut self,
        backend: &dyn StateBackend,
        project: &str,
        stage: &str,
    ) -> Result<usize, StateError> {
        let names = backend.list_resources(project, stage)?;
        let tx = self.conn.transaction().map_err(index_error)?;
        tx.execute("DELETE FROM resources", [])
            .map_err(index_error)?;
        for fqn in &names {
            let body = backend
                .read_resource(project, stage, fqn)?
                .ok_or(StateError::InvalidDocument)?;
            let row = row_from_document(&body)?;
            if row.fqn != *fqn {
                return Err(StateError::FqnMismatch);
            }
            let file_path = backend.resource_rel_path(project, stage, fqn)?;
            tx.execute(
                "INSERT INTO resources (fqn, resource_type, serial, input_hash, etag, observed_at, file_path)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    row.fqn,
                    row.resource_type,
                    i64::try_from(row.serial).unwrap_or(i64::MAX),
                    row.input_hash,
                    row.etag,
                    row.observed_at,
                    file_path,
                ],
            )
            .map_err(index_error)?;
        }
        let count = names.len();
        tx.commit().map_err(index_error)?;
        Ok(count)
    }

    /// Looks up one resource by fully-qualified name.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::Index`] when the query fails.
    pub fn get(&self, fqn: &str) -> Result<Option<IndexedResource>, StateError> {
        self.conn
            .query_row(
                "SELECT fqn, resource_type, serial, input_hash, etag, observed_at, file_path
                 FROM resources WHERE fqn = ?1",
                params![fqn],
                row_from_sql,
            )
            .optional()
            .map_err(index_error)
    }

    /// Every indexed resource, ordered by fully-qualified name.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::Index`] when the query fails.
    pub fn list(&self) -> Result<Vec<IndexedResource>, StateError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT fqn, resource_type, serial, input_hash, etag, observed_at, file_path
                 FROM resources ORDER BY fqn",
            )
            .map_err(index_error)?;
        let rows = stmt.query_map([], row_from_sql).map_err(index_error)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(index_error)?);
        }
        Ok(out)
    }
}

fn row_from_sql(row: &rusqlite::Row<'_>) -> rusqlite::Result<IndexedResource> {
    let serial: i64 = row.get(2)?;
    Ok(IndexedResource {
        fqn: row.get(0)?,
        resource_type: row.get(1)?,
        serial: u64::try_from(serial).unwrap_or(0),
        input_hash: row.get(3)?,
        etag: row.get(4)?,
        observed_at: row.get(5)?,
        file_path: row.get(6)?,
    })
}

fn row_from_document(body: &Value) -> Result<IndexedResource, StateError> {
    let fqn = required_string(body, &["fqn"])?;
    let resource_type = required_string(body, &["type", "resourceType", "resource_type"])?;
    let input_hash = required_string(body, &["inputHash", "input_hash"])?;
    let etag = required_string(body, &["etag"])?;
    let observed_at = required_string(body, &["observedAt", "observed_at"])?;
    let serial = body
        .get("serial")
        .and_then(Value::as_u64)
        .ok_or(StateError::InvalidDocument)?;
    Ok(IndexedResource {
        fqn,
        resource_type,
        serial,
        input_hash,
        etag,
        observed_at,
        file_path: String::new(),
    })
}

fn required_string(body: &Value, names: &[&str]) -> Result<String, StateError> {
    names
        .iter()
        .find_map(|name| body.get(*name).and_then(Value::as_str))
        .map(str::to_owned)
        .ok_or(StateError::InvalidDocument)
}
