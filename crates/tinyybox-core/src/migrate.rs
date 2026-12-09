//! Executing a plan. Every operation runs inside the caller's transaction, so
//! a failure halfway through leaves the file exactly as it was.

use rusqlite::Transaction;

use crate::diff::{Op, Plan};
use crate::error::Result;
use crate::sql::{
    add_column_sql, create_table_sql, link_statements, quote_ident, rebuild_statements,
    rename_column_sql, rename_table_sql,
};
use crate::types::TableDef;

/// Run `plan`. `tables` is the schema it leads to, used to resolve links.
pub fn execute(tx: &Transaction<'_>, plan: &Plan, tables: &[TableDef]) -> Result<()> {
    for op in &plan.ops {
        match op {
            Op::DropTable { table, .. } => {
                tx.execute_batch(&format!(
                    "DROP TABLE IF EXISTS {}",
                    quote_ident(&table.physical_name())
                ))?;
            }
            Op::RenameTable { from, to } => {
                tx.execute_batch(&rename_table_sql(from, to))?;
            }
            Op::CreateTable { table } => {
                tx.execute_batch(&create_table_sql(table, tables))?;
            }
            Op::AddColumn { table, column } => {
                tx.execute_batch(&add_column_sql(table, column, tables))?;
            }
            Op::RenameColumn { table, from, to } => {
                tx.execute_batch(&rename_column_sql(table, from, to))?;
            }
            Op::LinkColumn {
                table,
                column,
                target,
                key,
                ..
            } => {
                for statement in link_statements(table, column, target, key) {
                    tx.execute_batch(&statement)?;
                }
            }
            Op::RebuildTable { old, new, .. } => {
                for statement in rebuild_statements(new, old, tables) {
                    tx.execute_batch(&statement)?;
                }
            }
        }
    }
    Ok(())
}
