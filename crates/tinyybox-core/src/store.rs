//! Opening files, reading metadata, and applying plans atomically.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::types::ValueRef;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

use crate::diff::{self, Op, Plan};
use crate::error::{Error, Result};
use crate::link;
use crate::migrate;
use crate::records::{self, NewRecord};
use crate::sql::quote_ident;
use crate::types::{Project, TableDef, FORMAT_VERSION};
use crate::verify;

/// Magic number in the SQLite header, `TYBX` in ASCII. A file with a different
/// value is not ours and is never modified.
const APPLICATION_ID: i64 = 0x5459_4258;

const META_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS _tybx_meta (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS _tybx_objects (
  id         TEXT PRIMARY KEY,
  kind       TEXT NOT NULL,
  name       TEXT NOT NULL,
  position   INTEGER NOT NULL DEFAULT 0,
  definition TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  UNIQUE (kind, name)
);
"#;

#[derive(Debug, Clone)]
pub struct Meta {
    pub name: String,
    pub format_version: u32,
    pub created_at: String,
    pub updated_at: String,
    pub table_count: usize,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Copy)]
pub struct ApplyOptions {
    /// Allow operations that delete or reinterpret user data.
    pub allow_destructive: bool,
    /// Copy the file before changing it.
    pub backup: bool,
}

impl Default for ApplyOptions {
    fn default() -> Self {
        Self {
            allow_destructive: false,
            backup: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Applied {
    pub plan: Plan,
    pub backup: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct RowSet {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
}

pub struct Store {
    pub(crate) conn: Connection,
    path: PathBuf,
}

impl Store {
    /// Create a new empty file. Refuses to overwrite anything non-empty.
    pub fn create(path: impl AsRef<Path>, name: &str) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        if name.trim().is_empty() {
            return Err(Error::Invalid("project name is empty".into()));
        }
        if path.exists() && path.metadata()?.len() > 0 {
            return Err(Error::Invalid(format!(
                "{} already exists; choose another name or remove it first",
                path.display()
            )));
        }
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }

        let mut conn = connect(&path)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.pragma_update(None, "application_id", APPLICATION_ID)?;
        tx.pragma_update(None, "user_version", FORMAT_VERSION as i64)?;
        tx.execute_batch(META_SCHEMA)?;
        tx.execute(
            "INSERT INTO _tybx_meta (key, value) VALUES ('app_name', ?1)",
            params![name],
        )?;
        tx.execute(
            "INSERT INTO _tybx_meta (key, value) VALUES ('format_version', ?1)",
            params![FORMAT_VERSION.to_string()],
        )?;
        tx.execute(
            "INSERT INTO _tybx_meta (key, value) VALUES ('created_at', datetime('now'))",
            [],
        )?;
        tx.execute(
            "INSERT INTO _tybx_meta (key, value) VALUES ('updated_at', datetime('now'))",
            [],
        )?;
        tx.commit()?;

        Ok(Self { conn, path })
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        if !path.exists() {
            return Err(Error::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!(
                    "{} does not exist; create it with `tybx init`",
                    path.display()
                ),
            )));
        }

        let conn = connect(&path)?;
        let application_id: i64 = conn.query_row("PRAGMA application_id", [], |row| row.get(0))?;
        if application_id != APPLICATION_ID {
            return Err(Error::NotTinyybox { path });
        }
        let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version > FORMAT_VERSION as i64 {
            return Err(Error::UnsupportedFormat {
                found: version as u32,
                supported: FORMAT_VERSION,
            });
        }

        if !diff::table_exists(&conn, "_tybx_meta")? {
            return Err(Error::Invalid(
                "file claims to be a tinyybox file but has no metadata table".into(),
            ));
        }

        Ok(Self { conn, path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Escape hatch for tests and higher layers that need raw access.
    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    pub fn meta(&self) -> Result<Meta> {
        let name = self
            .meta_value("app_name")?
            .unwrap_or_else(|| "Untitled".to_string());
        let format_version = self
            .meta_value("format_version")?
            .and_then(|value| value.parse().ok())
            .unwrap_or(FORMAT_VERSION);
        let table_count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM _tybx_objects WHERE kind = 'table'",
            [],
            |row| row.get(0),
        )?;
        Ok(Meta {
            name,
            format_version,
            created_at: self.meta_value("created_at")?.unwrap_or_default(),
            updated_at: self.meta_value("updated_at")?.unwrap_or_default(),
            table_count: table_count as usize,
            path: self.path.clone(),
        })
    }

    /// The logical schema: table and column definitions, in display order.
    pub fn project(&self) -> Result<Project> {
        let mut project = Project::new(self.meta()?.name);
        let mut statement = self.conn.prepare(
            "SELECT definition FROM _tybx_objects
             WHERE kind = 'table'
             ORDER BY position, name",
        )?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        for row in rows {
            project.tables.push(serde_json::from_str(&row?)?);
        }
        Ok(project)
    }

    pub fn tables(&self) -> Result<Vec<TableDef>> {
        Ok(self.project()?.tables)
    }

    /// Compute what would change. Does not modify the file.
    pub fn plan(&self, project: &Project) -> Result<Plan> {
        project.validate()?;
        let old = self.tables()?;
        diff::plan(&self.conn, &old, project)
    }

    /// Bring the file in line with `project`, atomically.
    pub fn apply(&mut self, project: &Project, options: ApplyOptions) -> Result<Applied> {
        self.apply_with_records(project, options, &[])
    }

    /// Like [`Store::apply`], also filling tables it creates with `records`,
    /// all in the same transaction.
    pub fn apply_with_records(
        &mut self,
        project: &Project,
        options: ApplyOptions,
        records: &[NewRecord],
    ) -> Result<Applied> {
        project.validate()?;
        let old = self.tables()?;
        let plan = diff::plan(&self.conn, &old, project)?;

        for record in records {
            let table = records::find_table(&project.tables, &record.table)?;
            let created = plan
                .ops
                .iter()
                .any(|op| matches!(op, Op::CreateTable { table } if table.id == record.table));
            if !created {
                return Err(Error::Invalid(format!(
                    "`{}` already exists, so records cannot be loaded into it",
                    table.display_label()
                )));
            }
            records::check_new(table, &record.values)?;
        }
        self.carry_out(project, plan, options, records)
    }

    /// What [`Store::link`] would do. Does not modify the file.
    pub fn plan_link(&self, column: &str, key: &str) -> Result<Plan> {
        Ok(link::plan_link(&self.conn, &self.tables()?, column, key)?.1)
    }

    /// Turn the column with id `column` into a link to the table that has the
    /// column with id `key`: each value becomes a link to the record with an
    /// equal value there. Values not found get a new record.
    pub fn link(&mut self, column: &str, key: &str, options: ApplyOptions) -> Result<Applied> {
        let mut project = self.project()?;
        let (tables, plan) = link::plan_link(&self.conn, &project.tables, column, key)?;
        project.tables = tables;
        project.validate()?;
        self.carry_out(&project, plan, options, &[])
    }

    /// Gate, back up and commit a plan that leads to `project`.
    fn carry_out(
        &mut self,
        project: &Project,
        plan: Plan,
        options: ApplyOptions,
        records: &[NewRecord],
    ) -> Result<Applied> {
        if plan.destructive() && !options.allow_destructive {
            return Err(Error::Destructive(plan.destructive_reasons()));
        }

        // Metadata-only edits (labels, display order, project name) produce no
        // DDL, so the definition is written even when the plan is empty. A
        // brand-new file has nothing to lose, so it needs no backup.
        let backup = if !plan.is_empty() && !self.tables()?.is_empty() && options.backup {
            Some(self.backup()?)
        } else {
            None
        };

        // Rebuilding a table that others link to drops it for a moment, which
        // enforced foreign keys forbid. The switch has no effect inside a
        // transaction, so it surrounds it; links are checked before commit.
        self.conn.pragma_update(None, "foreign_keys", false)?;
        let result = self.commit(project, &plan, records);
        let restored = self.conn.pragma_update(None, "foreign_keys", true);
        result?;
        restored?;

        Ok(Applied { plan, backup })
    }

    fn commit(&mut self, project: &Project, plan: &Plan, records: &[NewRecord]) -> Result<()> {
        let created = self.created_at_lookup()?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        migrate::execute(&tx, plan, &project.tables)?;
        for record in records {
            let table = records::find_table(&project.tables, &record.table)?;
            records::insert_row(&tx, table, record.id, &record.values)?;
        }
        let broken = verify::broken_links(&tx)?;
        if broken > 0 {
            return Err(Error::Drift(vec![format!(
                "{broken} link(s) point to a missing record"
            )]));
        }

        tx.execute("DELETE FROM _tybx_objects WHERE kind = 'table'", [])?;
        for (position, table) in project.tables.iter().enumerate() {
            let definition = serde_json::to_string(table)?;
            tx.execute(
                "INSERT INTO _tybx_objects
                   (id, kind, name, position, definition, created_at, updated_at)
                 VALUES (?1, 'table', ?2, ?3, ?4, COALESCE(?5, datetime('now')), datetime('now'))",
                params![
                    table.id,
                    table.name,
                    position as i64,
                    definition,
                    created.get(&table.id).or_else(|| created.get(&table.name))
                ],
            )?;
        }
        tx.execute(
            "UPDATE _tybx_meta SET value = ?1 WHERE key = 'app_name'",
            params![project.name],
        )?;
        tx.execute(
            "UPDATE _tybx_meta SET value = datetime('now') WHERE key = 'updated_at'",
            [],
        )?;
        // Older formats are subsets of this one, so writing is upgrading.
        tx.pragma_update(None, "user_version", FORMAT_VERSION as i64)?;
        tx.execute(
            "UPDATE _tybx_meta SET value = ?1 WHERE key = 'format_version'",
            params![FORMAT_VERSION.to_string()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Compare the physical schema with the stored definitions. An empty list
    /// means the file is consistent.
    pub fn verify(&self) -> Result<Vec<String>> {
        verify::check(&self.conn, &self.project()?)
    }

    /// All table DDL as SQLite reports it, for inspection and export.
    pub fn ddl(&self) -> Result<Vec<(String, String)>> {
        let mut statement = self.conn.prepare(
            "SELECT name, sql FROM sqlite_master
             WHERE type = 'table' AND sql IS NOT NULL
             ORDER BY name",
        )?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let mut tables = Vec::new();
        for row in rows {
            tables.push(row?);
        }
        Ok(tables)
    }

    /// Read up to `limit` rows from a table. Accepts either the logical name
    /// (`products`) or the physical one (`t_products`).
    pub fn rows(&self, table: &str, limit: usize) -> Result<RowSet> {
        // Prefer the logical name: a table literally named `t_x` would
        // otherwise shadow the physical name of logical table `x`.
        let logical = format!("t_{table}");
        let physical = if diff::table_exists(&self.conn, &logical)? {
            logical
        } else if diff::table_exists(&self.conn, table)? {
            table.to_string()
        } else {
            return Err(Error::Invalid(format!("no table named `{table}`")));
        };
        let mut statement = self.conn.prepare(&format!(
            "SELECT * FROM {} LIMIT ?1",
            quote_ident(&physical)
        ))?;
        let columns: Vec<String> = statement
            .column_names()
            .map(|name| name.to_string())
            .collect();
        let mut cursor = statement.query([limit as i64])?;
        let mut rows = Vec::new();
        while let Some(row) = cursor.next()? {
            let mut values = Vec::with_capacity(columns.len());
            for index in 0..columns.len() {
                let value = match row.get_ref(index)? {
                    ValueRef::Null => None,
                    ValueRef::Integer(value) => Some(value.to_string()),
                    ValueRef::Real(value) => Some(value.to_string()),
                    ValueRef::Text(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
                    ValueRef::Blob(bytes) => Some(format!("<{} bytes>", bytes.len())),
                };
                values.push(value);
            }
            rows.push(values);
        }
        Ok(RowSet { columns, rows })
    }

    fn meta_value(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM _tybx_meta WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Indexed by both id and name so a rename keeps its original timestamp.
    fn created_at_lookup(&self) -> Result<HashMap<String, String>> {
        let mut statement = self
            .conn
            .prepare("SELECT id, name, created_at FROM _tybx_objects WHERE kind = 'table'")?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut map = HashMap::new();
        for row in rows {
            let (id, name, created_at) = row?;
            map.insert(id, created_at.clone());
            map.insert(name, created_at);
        }
        Ok(map)
    }

    /// Copy the whole database to a sibling file with `VACUUM INTO`, which
    /// produces a clean, consistent single file even if the source is in a
    /// non-default journal mode.
    fn backup(&self) -> Result<PathBuf> {
        let directory = match self.path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        let stem = self
            .path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("tinyybox");
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        let mut target = directory.join(format!("{stem}.backup-{seconds}.tybx"));
        let mut suffix = 1;
        while target.exists() {
            target = directory.join(format!("{stem}.backup-{seconds}-{suffix}.tybx"));
            suffix += 1;
        }
        self.conn.execute(
            "VACUUM INTO ?1",
            params![target.to_string_lossy().to_string()],
        )?;
        Ok(target)
    }
}

fn connect(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = FULL;")?;
    // DELETE journal keeps a project to exactly one file at rest. WAL would
    // leave -wal and -shm sidecars that users could unlink by accident.
    let _mode: String = conn.query_row("PRAGMA journal_mode = DELETE", [], |row| row.get(0))?;
    Ok(conn)
}
