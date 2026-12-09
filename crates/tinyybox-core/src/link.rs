//! Planning how to connect a column to another table. Read-only, like `diff`.

use rusqlite::{Connection, OptionalExtension};

use crate::diff::{Op, Plan};
use crate::error::{Error, Result};
use crate::sql::quote_ident;
use crate::types::{ColumnDef, ColumnType, TableDef};

/// Plan turning the column with id `column_id` into a link to the table that
/// has the column with id `key_id`, matching equal values. Also returns the
/// schema it leads to.
pub fn plan_link(
    conn: &Connection,
    tables: &[TableDef],
    column_id: &str,
    key_id: &str,
) -> Result<(Vec<TableDef>, Plan)> {
    let (source, column) = find_column(tables, column_id)?;
    let (target, key) = find_column(tables, key_id)?;
    let (linked_tables, linked_source) = linked_schema(tables, source, column, target, key)?;
    let (found, missing) = count_matches(conn, source, column, target, key)?;

    let ops = vec![
        Op::LinkColumn {
            table: source.physical_name(),
            column: column.name.clone(),
            target: target.physical_name(),
            key: key.name.clone(),
            found,
            missing,
        },
        Op::RebuildTable {
            table: source.physical_name(),
            old: source.clone(),
            new: linked_source,
            reasons: vec![format!("link `{}` to `{}`", column.name, target.name)],
            destructive: true,
        },
    ];
    Ok((linked_tables, Plan { ops }))
}

fn find_column<'a>(tables: &'a [TableDef], id: &str) -> Result<(&'a TableDef, &'a ColumnDef)> {
    tables
        .iter()
        .flat_map(|table| table.columns.iter().map(move |column| (table, column)))
        .find(|(_, column)| column.id == id)
        .ok_or_else(|| Error::Invalid(format!("no column with id `{id}`")))
}

/// The tables once `column` is a link, and the changed one by itself.
fn linked_schema(
    tables: &[TableDef],
    source: &TableDef,
    column: &ColumnDef,
    target: &TableDef,
    key: &ColumnDef,
) -> Result<(Vec<TableDef>, TableDef)> {
    if source.id == target.id {
        return Err(Error::Link("Choose columns in two different lists.".into()));
    }
    if column.ty != key.ty || ![ColumnType::Text, ColumnType::Integer].contains(&key.ty) {
        return Err(Error::Link(format!(
            "“{}” and “{}” cannot be connected: both must be text, or both whole numbers.",
            column.display_label(),
            key.display_label()
        )));
    }

    let mut linked_source = source.clone();
    for changed in &mut linked_source.columns {
        if changed.id == column.id {
            changed.ty = ColumnType::Link;
            changed.target = Some(target.id.clone());
            changed.default = None;
        }
    }
    let mut linked_tables = tables.to_vec();
    for table in &mut linked_tables {
        if table.id == source.id {
            *table = linked_source.clone();
        }
    }

    // A link shows the first column of its target, so that must be readable.
    let unreadable = linked_tables
        .iter()
        .flat_map(|table| &table.columns)
        .filter_map(|column| column.target_table(&linked_tables))
        .find(|table| {
            let first = table.columns.first();
            first.is_some_and(|column| column.ty == ColumnType::Link)
        });
    if let Some(table) = unreadable {
        return Err(Error::Link(format!(
            "The first column of “{}” names its records, so it cannot be a connection itself.",
            table.display_label()
        )));
    }
    Ok((linked_tables, linked_source))
}

/// How many different values of `column` are in `key`, and how many are not.
fn count_matches(
    conn: &Connection,
    source: &TableDef,
    column: &ColumnDef,
    target: &TableDef,
    key: &ColumnDef,
) -> Result<(i64, i64)> {
    let column_sql = quote_ident(&column.name);
    let key_sql = quote_ident(&key.name);
    let source_sql = quote_ident(&source.physical_name());
    let target_sql = quote_ident(&target.physical_name());

    let (distinct_count, found): (i64, i64) = conn.query_row(
        &format!(
            "SELECT COUNT(DISTINCT {column_sql}),
                    COUNT(DISTINCT CASE WHEN {column_sql} IN (SELECT {key_sql} FROM {target_sql})
                                        THEN {column_sql} END)
             FROM {source_sql}"
        ),
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if found == 0 && distinct_count > 0 {
        return Err(Error::Link(format!(
            "“{}” and “{}” have no values in common.",
            column.display_label(),
            key.display_label()
        )));
    }

    let repeated: Option<String> = conn
        .query_row(
            &format!(
                "SELECT CAST({key_sql} AS TEXT) FROM {target_sql}
                 WHERE {key_sql} IN (SELECT {column_sql} FROM {source_sql})
                 GROUP BY {key_sql} HAVING COUNT(*) > 1 LIMIT 1"
            ),
            [],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(value) = repeated {
        return Err(Error::Link(format!(
            "“{value}” appears more than once in “{}” of “{}”, so it is unclear which one is meant. Combine them first.",
            key.display_label(),
            target.display_label()
        )));
    }
    Ok((found, distinct_count - found))
}
