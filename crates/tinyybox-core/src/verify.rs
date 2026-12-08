//! Read-only checks that the physical schema still matches the definitions.
//!
//! This catches both tampering (someone changed the file with another tool)
//! and bugs in the planner. Choice lists are enforced by CHECK constraints,
//! which SQLite does not expose through `pragma table_info`, so those are not
//! compared here.

use std::collections::HashSet;

use rusqlite::Connection;

use crate::error::Result;
use crate::sql::{literal_sql, quote_ident};
use crate::types::Project;

struct PhysicalColumn {
    name: String,
    declared_type: String,
    not_null: bool,
    default: Option<String>,
    primary_key: bool,
}

pub fn check(conn: &Connection, project: &Project) -> Result<Vec<String>> {
    let mut issues = Vec::new();
    let managed: HashSet<String> = project.tables.iter().map(|t| t.physical_name()).collect();

    for table in &project.tables {
        let physical = table.physical_name();
        let columns = table_info(conn, &physical)?;
        if columns.is_empty() {
            issues.push(format!(
                "table `{}` ({physical}) is defined but missing from the file",
                table.display_label()
            ));
            continue;
        }

        match columns.iter().find(|c| c.name == "id") {
            None => issues.push(format!("{physical}: identity column `id` is missing")),
            Some(id) => {
                if !id.declared_type.eq_ignore_ascii_case("INTEGER") || !id.primary_key {
                    issues.push(format!(
                        "{physical}: `id` must be INTEGER PRIMARY KEY, found `{}`",
                        id.declared_type
                    ));
                }
            }
        }

        for column in &table.columns {
            let Some(actual) = columns.iter().find(|c| c.name == column.name) else {
                issues.push(format!(
                    "{physical}.{} is defined but missing from the file",
                    column.name
                ));
                continue;
            };
            if !actual
                .declared_type
                .eq_ignore_ascii_case(column.ty.sql_type())
            {
                issues.push(format!(
                    "{physical}.{}: stored as `{}`, definition says `{}`",
                    column.name,
                    actual.declared_type,
                    column.ty.sql_type()
                ));
            }
            if actual.not_null != column.required {
                issues.push(format!(
                    "{physical}.{}: {} in the file, definition says {}",
                    column.name,
                    if actual.not_null {
                        "required"
                    } else {
                        "optional"
                    },
                    if column.required {
                        "required"
                    } else {
                        "optional"
                    }
                ));
            }
            let links = foreign_keys(conn, &physical, &column.name)?;
            let target = column.target_table(&project.tables);
            let expected_links: Vec<String> =
                target.map(|t| t.physical_name()).into_iter().collect();
            if links != expected_links {
                issues.push(format!(
                    "{physical}.{}: links to {links:?}, definition says {expected_links:?}",
                    column.name
                ));
            }
            let expected = column.default.as_ref().map(literal_sql);
            if actual.default != expected {
                issues.push(format!(
                    "{physical}.{}: default is {:?}, definition says {:?}",
                    column.name, actual.default, expected
                ));
            }
        }

        for actual in &columns {
            if actual.name == "id" {
                continue;
            }
            if !table.columns.iter().any(|c| c.name == actual.name) {
                issues.push(format!(
                    "{physical}.{} exists in the file but not in the definition",
                    actual.name
                ));
            }
        }
    }

    let broken = broken_links(conn)?;
    if broken > 0 {
        issues.push(format!("{broken} link(s) point to a missing record"));
    }

    for physical in physical_tables(conn)? {
        if !managed.contains(&physical) {
            issues.push(format!(
                "table `{physical}` exists in the file but is not managed by the project"
            ));
        }
    }

    Ok(issues)
}

/// Number of rows whose link points nowhere.
pub fn broken_links(conn: &Connection) -> Result<i64> {
    Ok(
        conn.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
            row.get(0)
        })?,
    )
}

fn foreign_keys(conn: &Connection, table: &str, column: &str) -> Result<Vec<String>> {
    let mut statement = conn.prepare(
        "SELECT \"table\" FROM pragma_foreign_key_list(?1) WHERE \"from\" = ?2 ORDER BY id",
    )?;
    let rows = statement.query_map([table, column], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn physical_tables(conn: &Connection) -> Result<Vec<String>> {
    let mut statement = conn.prepare(
        "SELECT name FROM sqlite_master
         WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
         ORDER BY name",
    )?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    let mut tables = Vec::new();
    for row in rows {
        let name = row?;
        if name.starts_with("t_") {
            tables.push(name);
        }
    }
    Ok(tables)
}

fn table_info(conn: &Connection, table: &str) -> Result<Vec<PhysicalColumn>> {
    let sql = format!("PRAGMA table_info({})", quote_ident(table));
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map([], |row| {
        Ok(PhysicalColumn {
            name: row.get(1)?,
            declared_type: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
            not_null: row.get::<_, i64>(3)? != 0,
            default: row.get(4)?,
            primary_key: row.get::<_, i64>(5)? != 0,
        })
    })?;
    let mut columns = Vec::new();
    for row in rows {
        columns.push(row?);
    }
    Ok(columns)
}
