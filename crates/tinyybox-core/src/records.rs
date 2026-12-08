//! Reading and editing rows. Every edit is one transaction and returns an
//! [`Undo`] holding the previous state of each row it touched.

use std::collections::BTreeMap;

use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::sql::quote_ident;
use crate::store::Store;
use crate::types::{value_fits, ColumnDef, ColumnType, Literal, TableDef};

/// Cell values keyed by column id. `None` is an empty cell.
pub type Values = BTreeMap<String, Option<Literal>>;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Record {
    pub id: i64,
    pub values: Values,
    /// Display text for link columns, keyed by column id.
    pub labels: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecordPage {
    /// Number of matching records, ignoring the page limit.
    pub total: i64,
    pub records: Vec<Record>,
}

/// A record a link column can point at.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LinkOption {
    pub id: i64,
    pub label: String,
}

/// A row for a table created in the same apply. Ids are explicit so other new
/// rows can link to it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewRecord {
    pub table: String,
    pub id: i64,
    pub values: Values,
}

/// Reverses one edit. Undo edits newest first, and discard them all after a
/// schema change: they address columns by physical name.
#[derive(Debug, Clone)]
pub struct Undo {
    rows: Vec<Snapshot>,
}

#[derive(Debug, Clone)]
struct Snapshot {
    table: String,
    id: i64,
    /// `None` means the row did not exist.
    before: Option<Vec<(String, SqlValue)>>,
}

#[derive(Debug, Clone)]
pub struct Change {
    pub id: i64,
    pub undo: Undo,
}

impl Store {
    /// One page of records in id order, optionally only those containing
    /// `search` in any column.
    pub fn records(
        &self,
        table_id: &str,
        search: &str,
        limit: u32,
        offset: u32,
    ) -> Result<RecordPage> {
        let tables = self.tables()?;
        let table = find_table(&tables, table_id)?;
        let displays: Vec<String> = table
            .columns
            .iter()
            .map(|column| display_sql(column, &tables))
            .collect();

        let filter = displays
            .iter()
            .map(|display| format!("{display} LIKE ?1 ESCAPE '\\'"))
            .collect::<Vec<_>>()
            .join(" OR ");
        let source = format!(
            "FROM {} AS r WHERE ?1 = '%%' OR {filter}",
            quote_ident(&table.physical_name())
        );
        let pattern = like_pattern(search);

        let total = self.conn.query_row(
            &format!("SELECT COUNT(*) {source}"),
            params![pattern],
            |row| row.get(0),
        )?;

        let mut fields = vec!["r.\"id\"".to_string()];
        for (column, display) in table.columns.iter().zip(&displays) {
            fields.push(format!("r.{}", quote_ident(&column.name)));
            fields.push(display.clone());
        }
        let mut statement = self.conn.prepare(&format!(
            "SELECT {} {source} ORDER BY r.\"id\" LIMIT ?2 OFFSET ?3",
            fields.join(", ")
        ))?;
        let mut cursor = statement.query(params![pattern, limit, offset])?;
        let mut records = Vec::new();
        while let Some(row) = cursor.next()? {
            let mut values = Values::new();
            let mut labels = BTreeMap::new();
            for (index, column) in table.columns.iter().enumerate() {
                let value = read_literal(column, row.get_ref(1 + index * 2)?);
                values.insert(column.id.clone(), value);
                if column.ty == ColumnType::Link {
                    if let Some(label) = row.get::<_, Option<String>>(2 + index * 2)? {
                        labels.insert(column.id.clone(), label);
                    }
                }
            }
            records.push(Record {
                id: row.get(0)?,
                values,
                labels,
            });
        }
        Ok(RecordPage { total, records })
    }

    /// Suggestions for a link column: records of `table_id` whose first column
    /// contains `search`, names starting with it first.
    pub fn link_options(
        &self,
        table_id: &str,
        search: &str,
        limit: u32,
    ) -> Result<Vec<LinkOption>> {
        let tables = self.tables()?;
        let table = find_table(&tables, table_id)?;
        let Some(first) = table.columns.first() else {
            return Ok(Vec::new());
        };
        let contains = like_pattern(search);
        let starts = contains.strip_prefix('%').unwrap_or(&contains);
        let mut statement = self.conn.prepare(&format!(
            "SELECT id, label FROM (SELECT r.\"id\" AS id, COALESCE({}, '') AS label FROM {} AS r)
             WHERE label LIKE ?1 ESCAPE '\\'
             ORDER BY label LIKE ?2 ESCAPE '\\' DESC, label COLLATE NOCASE, id LIMIT ?3",
            display_sql(first, &tables),
            quote_ident(&table.physical_name())
        ))?;
        let rows = statement.query_map(params![contains, starts, limit], |row| {
            Ok(LinkOption {
                id: row.get(0)?,
                label: row.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Add a record. Columns missing from `values` get their default.
    pub fn insert_record(&mut self, table_id: &str, values: &Values) -> Result<Change> {
        let tables = self.tables()?;
        let table = find_table(&tables, table_id)?;
        let cells = check_new(table, values)?;
        check_links(&self.conn, &tables, &cells)?;
        let id = insert_cells(&self.conn, &table.physical_name(), None, &sql_cells(&cells))?;
        Ok(Change {
            id,
            undo: Undo {
                rows: vec![Snapshot {
                    table: table.physical_name(),
                    id,
                    before: None,
                }],
            },
        })
    }

    /// Change the given cells of one record, leaving the others alone.
    pub fn update_record(&mut self, table_id: &str, id: i64, values: &Values) -> Result<Change> {
        let tables = self.tables()?;
        let table = find_table(&tables, table_id)?;
        let cells = cells(table, values)?;
        check_links(&self.conn, &tables, &cells)?;
        let new = sql_cells(&cells);

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let names: Vec<&str> = new.iter().map(|(name, _)| name.as_str()).collect();
        let before = snapshot(&tx, table, id, &names)?;
        if !new.is_empty() {
            update_row(&tx, &table.physical_name(), id, &new)?;
        }
        tx.commit()?;
        Ok(Change {
            id,
            undo: Undo { rows: vec![before] },
        })
    }

    /// Delete one record. Refused while other records link to it.
    pub fn delete_record(&mut self, table_id: &str, id: i64) -> Result<Change> {
        let tables = self.tables()?;
        let table = find_table(&tables, table_id)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let before = snapshot_all(&tx, table, id)?;
        let mut count = 0;
        for (source, column) in links_to(&tables, table_id) {
            count += linking_rows(&tx, source, column, id)?.len();
        }
        if count > 0 {
            return Err(Error::InUse { count });
        }
        delete_row(&tx, &table.physical_name(), id)?;
        tx.commit()?;
        Ok(Change {
            id,
            undo: Undo { rows: vec![before] },
        })
    }

    /// Merge `others` into `keep`: everything linked to them is moved to
    /// `keep`, whose own values stay as they are, and `others` are deleted.
    pub fn combine_records(&mut self, table_id: &str, keep: i64, others: &[i64]) -> Result<Change> {
        if others.is_empty() || others.contains(&keep) {
            return Err(Error::Invalid(
                "choose at least two different records to combine".into(),
            ));
        }
        let tables = self.tables()?;
        let table = find_table(&tables, table_id)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        snapshot_all(&tx, table, keep)?;

        // All snapshots precede all writes. Deleted rows come first so that
        // undo recreates them whole before restoring single link cells.
        let mut rows = Vec::new();
        for other in others {
            rows.push(snapshot_all(&tx, table, *other)?);
        }
        let mut moves = Vec::new();
        for (source, column) in links_to(&tables, table_id) {
            for other in others {
                for id in linking_rows(&tx, source, column, *other)? {
                    rows.push(snapshot(&tx, source, id, &[&column.name])?);
                    moves.push((source.physical_name(), id, column.name.clone()));
                }
            }
        }

        for (physical, id, column) in moves {
            update_row(&tx, &physical, id, &[(column, SqlValue::Integer(keep))])?;
        }
        for other in others {
            delete_row(&tx, &table.physical_name(), *other)?;
        }
        tx.commit()?;
        Ok(Change {
            id: keep,
            undo: Undo { rows },
        })
    }

    /// Put back the rows an edit touched.
    pub fn undo(&mut self, undo: &Undo) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Rows may be restored before the rows they link to.
        tx.pragma_update(None, "defer_foreign_keys", true)?;
        for row in &undo.rows {
            match &row.before {
                None => delete_row(&tx, &row.table, row.id)?,
                Some(cells) => {
                    if cells.is_empty() {
                        continue;
                    }
                    if update_row(&tx, &row.table, row.id, cells)? == 0 {
                        insert_cells(&tx, &row.table, Some(row.id), cells)?;
                    }
                }
            }
        }
        tx.commit()?;
        Ok(())
    }
}

pub(crate) fn find_table<'a>(tables: &'a [TableDef], id: &str) -> Result<&'a TableDef> {
    tables
        .iter()
        .find(|table| table.id == id)
        .ok_or_else(|| Error::Invalid(format!("no table with id `{id}`")))
}

/// Check the values of a new row, including required columns it leaves out.
pub(crate) fn check_new<'a>(table: &'a TableDef, values: &'a Values) -> Result<Vec<Cell<'a>>> {
    let cells = cells(table, values)?;
    for column in &table.columns {
        if column.required && column.default.is_none() && !values.contains_key(&column.id) {
            return Err(rejected(column, "needs a value"));
        }
    }
    Ok(cells)
}

pub(crate) fn insert_row(
    conn: &Connection,
    table: &TableDef,
    id: i64,
    values: &Values,
) -> Result<i64> {
    let cells = sql_cells(&cells(table, values)?);
    insert_cells(conn, &table.physical_name(), Some(id), &cells)
}

/// A column and the checked value to store in it.
type Cell<'a> = (&'a ColumnDef, &'a Option<Literal>);

fn sql_cells(cells: &[Cell<'_>]) -> Vec<(String, SqlValue)> {
    cells
        .iter()
        .map(|(column, value)| (column.name.clone(), to_sql(value)))
        .collect()
}

/// Pair each value with its column, rejecting values that do not fit.
fn cells<'a>(table: &'a TableDef, values: &'a Values) -> Result<Vec<Cell<'a>>> {
    let mut cells = Vec::with_capacity(values.len());
    for (id, value) in values {
        let column = table
            .columns
            .iter()
            .find(|column| &column.id == id)
            .ok_or_else(|| {
                Error::Invalid(format!(
                    "`{}` has no column with id `{id}`",
                    table.display_label()
                ))
            })?;
        match value {
            None if column.required => return Err(rejected(column, "needs a value")),
            Some(value) if !value_fits(column, value) => {
                return Err(rejected(
                    column,
                    &format!("cannot hold this value; it expects {}", column.ty.as_str()),
                ));
            }
            _ => {}
        }
        cells.push((column, value));
    }
    Ok(cells)
}

fn rejected(column: &ColumnDef, reason: &str) -> Error {
    Error::Value {
        column: column.display_label().to_string(),
        reason: reason.to_string(),
    }
}

/// Foreign keys enforce this too, but cannot say which column is wrong.
fn check_links(conn: &Connection, tables: &[TableDef], cells: &[Cell<'_>]) -> Result<()> {
    for (column, value) in cells {
        let (Some(target), Some(Literal::Int(id))) = (column.target_table(tables), value) else {
            continue;
        };
        if !row_exists(conn, target, *id)? {
            return Err(rejected(column, "points to a record that does not exist"));
        }
    }
    Ok(())
}

fn row_exists(conn: &Connection, table: &TableDef, id: i64) -> Result<bool> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT 1 FROM {} WHERE \"id\" = ?1",
                quote_ident(&table.physical_name())
            ),
            [id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Every link column that points at `table_id`, with the table it is in.
fn links_to<'a>(
    tables: &'a [TableDef],
    table_id: &'a str,
) -> impl Iterator<Item = (&'a TableDef, &'a ColumnDef)> {
    tables.iter().flat_map(move |table| {
        table
            .columns
            .iter()
            .filter(move |column| column.target.as_deref() == Some(table_id))
            .map(move |column| (table, column))
    })
}

fn linking_rows(
    conn: &Connection,
    source: &TableDef,
    column: &ColumnDef,
    id: i64,
) -> Result<Vec<i64>> {
    let mut statement = conn.prepare(&format!(
        "SELECT \"id\" FROM {} WHERE {} = ?1 ORDER BY \"id\"",
        quote_ident(&source.physical_name()),
        quote_ident(&column.name)
    ))?;
    let rows = statement.query_map([id], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn snapshot_all(conn: &Connection, table: &TableDef, id: i64) -> Result<Snapshot> {
    let names: Vec<&str> = table.columns.iter().map(|c| c.name.as_str()).collect();
    snapshot(conn, table, id, &names)
}

fn snapshot(conn: &Connection, table: &TableDef, id: i64, names: &[&str]) -> Result<Snapshot> {
    let physical = table.physical_name();
    let mut fields = vec![quote_ident("id")];
    fields.extend(names.iter().map(|name| quote_ident(name)));
    let before = conn
        .query_row(
            &format!(
                "SELECT {} FROM {} WHERE \"id\" = ?1",
                fields.join(", "),
                quote_ident(&physical)
            ),
            [id],
            |row| {
                names
                    .iter()
                    .enumerate()
                    .map(|(index, name)| Ok((name.to_string(), row.get(index + 1)?)))
                    .collect::<rusqlite::Result<Vec<_>>>()
            },
        )
        .optional()?
        .ok_or_else(|| Error::RecordNotFound {
            table: table.display_label().to_string(),
            id,
        })?;
    Ok(Snapshot {
        table: physical,
        id,
        before: Some(before),
    })
}

fn insert_cells(
    conn: &Connection,
    physical: &str,
    id: Option<i64>,
    cells: &[(String, SqlValue)],
) -> Result<i64> {
    let mut names: Vec<String> = cells.iter().map(|(name, _)| quote_ident(name)).collect();
    let mut values: Vec<SqlValue> = cells.iter().map(|(_, value)| value.clone()).collect();
    if let Some(id) = id {
        names.push(quote_ident("id"));
        values.push(SqlValue::Integer(id));
    }
    let table = quote_ident(physical);
    let sql = if names.is_empty() {
        format!("INSERT INTO {table} DEFAULT VALUES")
    } else {
        let marks = vec!["?"; names.len()].join(", ");
        format!(
            "INSERT INTO {table} ({}) VALUES ({marks})",
            names.join(", ")
        )
    };
    conn.prepare_cached(&sql)?
        .execute(params_from_iter(values))?;
    Ok(conn.last_insert_rowid())
}

fn update_row(
    conn: &Connection,
    physical: &str,
    id: i64,
    cells: &[(String, SqlValue)],
) -> Result<usize> {
    let sets = cells
        .iter()
        .map(|(name, _)| format!("{} = ?", quote_ident(name)))
        .collect::<Vec<_>>()
        .join(", ");
    let mut values: Vec<SqlValue> = cells.iter().map(|(_, value)| value.clone()).collect();
    values.push(SqlValue::Integer(id));
    Ok(conn.execute(
        &format!(
            "UPDATE {} SET {sets} WHERE \"id\" = ?",
            quote_ident(physical)
        ),
        params_from_iter(values),
    )?)
}

fn delete_row(conn: &Connection, physical: &str, id: i64) -> Result<()> {
    conn.execute(
        &format!("DELETE FROM {} WHERE \"id\" = ?1", quote_ident(physical)),
        [id],
    )?;
    Ok(())
}

fn to_sql(value: &Option<Literal>) -> SqlValue {
    match value {
        None => SqlValue::Null,
        Some(Literal::Bool(value)) => SqlValue::Integer(i64::from(*value)),
        Some(Literal::Int(value)) => SqlValue::Integer(*value),
        Some(Literal::Real(value)) => SqlValue::Real(*value),
        Some(Literal::Text(value)) => SqlValue::Text(value.clone()),
    }
}

fn read_literal(column: &ColumnDef, value: ValueRef<'_>) -> Option<Literal> {
    match value {
        ValueRef::Null => None,
        ValueRef::Integer(value) if column.ty == ColumnType::Bool => {
            Some(Literal::Bool(value != 0))
        }
        ValueRef::Integer(value) => Some(Literal::Int(value)),
        ValueRef::Real(value) => Some(Literal::Real(value)),
        ValueRef::Text(bytes) => Some(Literal::Text(String::from_utf8_lossy(bytes).into_owned())),
        ValueRef::Blob(bytes) => Some(Literal::Text(format!("<{} bytes>", bytes.len()))),
    }
}

/// SQL for the text a user sees in a column of the row aliased `r`. A link
/// shows the first column of the record it points to.
fn display_sql(column: &ColumnDef, tables: &[TableDef]) -> String {
    let own = format!("r.{}", quote_ident(&column.name));
    let target = column.target_table(tables);
    match target.and_then(|table| Some((table, table.columns.first()?))) {
        Some((table, first)) => format!(
            "(SELECT CAST(x.{} AS TEXT) FROM {} AS x WHERE x.\"id\" = {own})",
            quote_ident(&first.name),
            quote_ident(&table.physical_name())
        ),
        None if column.ty == ColumnType::Money => format!("printf('%.2f', {own} / 100.0)"),
        None => format!("CAST({own} AS TEXT)"),
    }
}

fn like_pattern(search: &str) -> String {
    let escaped = search
        .trim()
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}
