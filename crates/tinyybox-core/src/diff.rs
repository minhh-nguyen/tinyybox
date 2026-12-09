//! Comparing the stored definition with a target definition.
//!
//! Planning is read-only: it inspects the file, validates that every change is
//! representable, and produces an ordered list of operations. Applying the plan
//! is a separate step so the UI can show the user what will happen first.

use std::collections::HashSet;

use rusqlite::Connection;

use crate::error::{Error, Result};
use crate::sql::{literal_sql, quote_ident};
use crate::types::{ColumnDef, ColumnType, Literal, Project, TableDef};

#[derive(Debug, Clone)]
pub enum Op {
    DropTable {
        table: TableDef,
        rows: i64,
    },
    RenameTable {
        from: String,
        to: String,
    },
    CreateTable {
        table: TableDef,
    },
    AddColumn {
        table: String,
        column: ColumnDef,
    },
    RenameColumn {
        table: String,
        from: String,
        to: String,
    },
    /// Replace values by the ids of the records they name. The rebuild that
    /// changes the column's type follows.
    LinkColumn {
        table: String,
        column: String,
        target: String,
        key: String,
        /// Different values that name a record, and that need a new one.
        found: i64,
        missing: i64,
    },
    RebuildTable {
        table: String,
        old: TableDef,
        new: TableDef,
        reasons: Vec<String>,
        destructive: bool,
    },
}

impl Op {
    pub fn is_destructive(&self) -> bool {
        match self {
            Op::DropTable { .. } | Op::LinkColumn { .. } => true,
            Op::RebuildTable { destructive, .. } => *destructive,
            _ => false,
        }
    }

    pub fn summary(&self) -> String {
        match self {
            Op::DropTable { table, rows } => {
                format!("drop table `{}` ({rows} rows)", table.display_label())
            }
            Op::RenameTable { from, to } => format!("rename table `{from}` to `{to}`"),
            Op::CreateTable { table } => format!(
                "create table `{}` ({})",
                table.display_label(),
                table.physical_name()
            ),
            Op::AddColumn { table, column } => {
                format!(
                    "add column `{table}.{}` ({})",
                    column.name,
                    column.ty.as_str()
                )
            }
            Op::RenameColumn { table, from, to } => {
                format!("rename column `{table}.{from}` to `{to}`")
            }
            Op::LinkColumn {
                table,
                column,
                target,
                key,
                missing,
                ..
            } => format!(
                "link `{table}.{column}` to `{target}.{key}`, adding {missing} record(s) [destructive]"
            ),
            Op::RebuildTable {
                table,
                reasons,
                destructive,
                ..
            } => {
                let marker = if *destructive { " [destructive]" } else { "" };
                format!("rebuild table `{table}`: {}{marker}", reasons.join("; "))
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub ops: Vec<Op>,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    pub fn destructive(&self) -> bool {
        self.ops.iter().any(Op::is_destructive)
    }

    pub fn destructive_reasons(&self) -> Vec<String> {
        self.ops
            .iter()
            .filter(|op| op.is_destructive())
            .map(Op::summary)
            .collect()
    }

    pub fn summary(&self) -> Vec<String> {
        self.ops.iter().map(Op::summary).collect()
    }
}

/// Build the plan that turns the stored schema into `project`.
pub fn plan(conn: &Connection, old: &[TableDef], project: &Project) -> Result<Plan> {
    // Pair old tables with new ones. Matching on the stable id first and the
    // physical name second means a hand-edited id does not look like
    // drop-and-create.
    let mut taken = vec![false; old.len()];
    let mut assignment: Vec<Option<usize>> = vec![None; project.tables.len()];

    for (ni, new_table) in project.tables.iter().enumerate() {
        if let Some(oi) = old.iter().position(|o| o.id == new_table.id) {
            if !taken[oi] {
                taken[oi] = true;
                assignment[ni] = Some(oi);
            }
        }
    }
    for (ni, new_table) in project.tables.iter().enumerate() {
        if assignment[ni].is_some() {
            continue;
        }
        if let Some(oi) = old
            .iter()
            .enumerate()
            .position(|(i, o)| !taken[i] && o.name == new_table.name)
        {
            taken[oi] = true;
            assignment[ni] = Some(oi);
        }
    }

    let dropped: Vec<&TableDef> = old
        .iter()
        .enumerate()
        .filter(|(i, _)| !taken[*i])
        .map(|(_, t)| t)
        .collect();
    let dropped_names: HashSet<String> = dropped.iter().map(|t| t.physical_name()).collect();

    let mut drops = Vec::new();
    for table in &dropped {
        drops.push(Op::DropTable {
            table: (*table).clone(),
            rows: count_rows(conn, &table.physical_name())?,
        });
    }

    // Renames are collected separately so they run before creates: a new table
    // may legitimately reuse the name a different table is moving away from.
    let mut renames = Vec::new();
    let mut rename_from = HashSet::new();
    let mut rename_to = HashSet::new();
    for (ni, new_table) in project.tables.iter().enumerate() {
        let Some(oi) = assignment[ni] else { continue };
        let old_table = &old[oi];
        let (from, to) = (old_table.physical_name(), new_table.physical_name());
        if from != to {
            rename_from.insert(from.clone());
            rename_to.insert(to.clone());
            renames.push((from, to));
        }
    }
    if let Some(collision) = rename_to.intersection(&rename_from).next() {
        return Err(Error::Invalid(format!(
            "renaming tables in a cycle through `{collision}` is not supported; do it in two separate applies"
        )));
    }

    let mut creates = Vec::new();
    let mut changes = Vec::new();

    for (ni, new_table) in project.tables.iter().enumerate() {
        match assignment[ni] {
            None => {
                let physical = new_table.physical_name();
                // The name may be occupied by a table this same apply drops or
                // renames away; those operations run first.
                let freed = dropped_names.contains(&physical) || rename_from.contains(&physical);
                if !freed && table_exists(conn, &physical)? {
                    return Err(Error::Invalid(format!(
                        "refusing to create `{physical}`: a table with that name already exists in the file but is not part of the project definition"
                    )));
                }
                creates.push(Op::CreateTable {
                    table: new_table.clone(),
                });
            }
            Some(oi) => {
                diff_table(conn, &old[oi], new_table, &mut changes)?;
            }
        }
    }

    // A rename target may collide with an unmanaged table that is not part of
    // the definitions at all.
    for (from, to) in &renames {
        if !dropped_names.contains(to) && table_exists(conn, to)? {
            return Err(Error::Invalid(format!(
                "refusing to rename `{from}` to `{to}`: a table with that name already exists in the file"
            )));
        }
    }

    let mut ops = Vec::new();
    ops.extend(drops);
    ops.extend(
        renames
            .into_iter()
            .map(|(from, to)| Op::RenameTable { from, to }),
    );
    ops.extend(creates);
    ops.extend(changes);
    Ok(Plan { ops })
}

fn diff_table(conn: &Connection, old: &TableDef, new: &TableDef, out: &mut Vec<Op>) -> Result<()> {
    let old_physical = old.physical_name();
    let rows = count_rows(conn, &old_physical)?;

    let mut taken = vec![false; old.columns.len()];
    let mut pairs: Vec<(Option<&ColumnDef>, &ColumnDef)> = Vec::new();
    for new_column in &new.columns {
        let mut index = None;
        for (i, old_column) in old.columns.iter().enumerate() {
            if !taken[i] && old_column.id == new_column.id {
                index = Some(i);
                break;
            }
        }
        if index.is_none() {
            for (i, old_column) in old.columns.iter().enumerate() {
                if !taken[i] && old_column.name == new_column.name {
                    index = Some(i);
                    break;
                }
            }
        }
        match index {
            Some(i) => {
                taken[i] = true;
                pairs.push((Some(&old.columns[i]), new_column));
            }
            None => pairs.push((None, new_column)),
        }
    }

    let dropped: Vec<&ColumnDef> = old
        .columns
        .iter()
        .enumerate()
        .filter(|(i, _)| !taken[*i])
        .map(|(_, c)| c)
        .collect();

    let mut reasons = Vec::new();
    let mut destructive = false;

    if !dropped.is_empty() {
        let names = dropped
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        reasons.push(format!("drop column(s) {names}"));
        destructive = true;
    }

    for (old_column, new_column) in &pairs {
        match old_column {
            None => {
                if new_column.required && new_column.default.is_none() {
                    if rows > 0 {
                        return Err(Error::Invalid(format!(
                            "table `{}` already has {rows} row(s); give the new required column `{}` a default, or make it optional",
                            new.display_label(),
                            new_column.display_label()
                        )));
                    }
                    // SQLite cannot add a NOT NULL column without a default,
                    // even to an empty table, so rebuild instead.
                    reasons.push(format!(
                        "add required column `{}` to an empty table",
                        new_column.name
                    ));
                }
            }
            Some(old_column) => {
                // A link is meaningless as anything else, and money counts
                // cents: no copy can convert either, so only empty columns
                // may change.
                let retargeted = old_column.target != new_column.target;
                let unconvertible = old_column.ty != new_column.ty
                    && [old_column.ty, new_column.ty].contains(&ColumnType::Money)
                    && ![old_column.ty, new_column.ty].contains(&ColumnType::Integer);
                if (retargeted || unconvertible)
                    && rows > count_nulls(conn, &old_physical, &old_column.name)?
                {
                    return Err(Error::Invalid(format!(
                        "cannot change the type of `{}.{}` while it contains values",
                        new.display_label(),
                        new_column.display_label()
                    )));
                }
                if retargeted && old_column.ty == new_column.ty {
                    reasons.push(format!("change what `{}` links to", new_column.name));
                    destructive = true;
                }
                if old_column.ty != new_column.ty {
                    reasons.push(format!(
                        "change `{}` from {} to {}",
                        old_column.name,
                        old_column.ty.as_str(),
                        new_column.ty.as_str()
                    ));
                    destructive = true;
                }
                if old_column.required != new_column.required {
                    reasons.push(if new_column.required {
                        format!("make `{}` required", new_column.name)
                    } else {
                        format!("make `{}` optional", new_column.name)
                    });
                }
                if old_column.default != new_column.default {
                    reasons.push(format!("change the default of `{}`", new_column.name));
                }
                if old_column.choices != new_column.choices {
                    reasons.push(format!("change the choices of `{}`", new_column.name));
                }
            }
        }
    }

    // Every reason calls for a rebuild; without one, ALTER TABLE is enough.
    let must_rebuild = !reasons.is_empty();
    if must_rebuild && rows > 0 {
        for (old_column, new_column) in &pairs {
            let Some(old_column) = old_column else {
                continue;
            };
            if new_column.required && !old_column.required {
                let nulls = count_nulls(conn, &old_physical, &old_column.name)?;
                if nulls > 0 {
                    return Err(Error::Invalid(format!(
                        "cannot make `{}.{}` required: {nulls} row(s) have no value there",
                        new.display_label(),
                        new_column.display_label()
                    )));
                }
            }
            let choice_changed = new_column.ty == ColumnType::Choice
                && (old_column.ty != ColumnType::Choice
                    || old_column.choices != new_column.choices);
            if choice_changed {
                let bad = count_outside_choices(
                    conn,
                    &old_physical,
                    &old_column.name,
                    &new_column.choices,
                )?;
                if bad > 0 {
                    return Err(Error::Invalid(format!(
                        "cannot update the choices of `{}.{}`: {bad} row(s) hold a value outside the new list",
                        new.display_label(),
                        new_column.display_label()
                    )));
                }
            }
        }
    }

    if must_rebuild {
        out.push(Op::RebuildTable {
            table: new.physical_name(),
            old: old.clone(),
            new: new.clone(),
            reasons,
            destructive,
        });
        return Ok(());
    }

    // Cheap path: ALTER RENAME COLUMN / ADD COLUMN. The table name is the new
    // one because renames run before this phase.
    let physical = new.physical_name();
    for (old_column, new_column) in &pairs {
        if let Some(old_column) = old_column {
            if old_column.name != new_column.name {
                out.push(Op::RenameColumn {
                    table: physical.clone(),
                    from: old_column.name.clone(),
                    to: new_column.name.clone(),
                });
            }
        }
    }
    for (old_column, new_column) in &pairs {
        if old_column.is_none() {
            out.push(Op::AddColumn {
                table: physical.clone(),
                column: (*new_column).clone(),
            });
        }
    }

    Ok(())
}

pub(crate) fn table_exists(conn: &Connection, table: &str) -> Result<bool> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [table],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

fn count_rows(conn: &Connection, table: &str) -> Result<i64> {
    if !table_exists(conn, table)? {
        return Ok(0);
    }
    Ok(conn.query_row(
        &format!("SELECT COUNT(*) FROM {}", quote_ident(table)),
        [],
        |row| row.get(0),
    )?)
}

fn count_nulls(conn: &Connection, table: &str, column: &str) -> Result<i64> {
    Ok(conn.query_row(
        &format!(
            "SELECT COUNT(*) FROM {} WHERE {} IS NULL",
            quote_ident(table),
            quote_ident(column)
        ),
        [],
        |row| row.get(0),
    )?)
}

fn count_outside_choices(
    conn: &Connection,
    table: &str,
    column: &str,
    choices: &[String],
) -> Result<i64> {
    if choices.is_empty() {
        return Ok(0);
    }
    let list = choices
        .iter()
        .map(|choice| literal_sql(&Literal::Text(choice.clone())))
        .collect::<Vec<_>>()
        .join(", ");
    let quoted_column = quote_ident(column);
    Ok(conn.query_row(
        &format!(
            "SELECT COUNT(*) FROM {} WHERE {quoted_column} IS NOT NULL AND CAST({quoted_column} AS TEXT) NOT IN ({list})",
            quote_ident(table)
        ),
        [],
        |row| row.get(0),
    )?)
}
