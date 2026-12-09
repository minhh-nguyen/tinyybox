//! SQL generation. Everything that touches identifiers or literals goes
//! through these helpers so there is one place to get quoting right.

use crate::types::{ColumnDef, ColumnType, Literal, TableDef};

/// Quote an identifier for SQLite. Doubling embedded quotes is the only
/// escaping SQLite needs inside a quoted identifier.
pub fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Render a constant as a SQL literal.
pub fn literal_sql(value: &Literal) -> String {
    match value {
        Literal::Bool(true) => "1".into(),
        Literal::Bool(false) => "0".into(),
        Literal::Int(v) => v.to_string(),
        Literal::Real(v) => {
            if v.is_finite() {
                v.to_string()
            } else {
                // Validation rejects non-finite defaults; this is belt and
                // braces so a bad value can never produce broken SQL.
                "NULL".into()
            }
        }
        Literal::Text(s) => format!("'{}'", s.replace('\'', "''")),
    }
}

/// One column definition, without the leading comma. `tables` is the target
/// schema, used to resolve links.
pub fn column_ddl(column: &ColumnDef, tables: &[TableDef]) -> String {
    let mut sql = format!("{} {}", quote_ident(&column.name), column.ty.sql_type());
    if column.required {
        sql.push_str(" NOT NULL");
    }
    if let Some(default) = &column.default {
        sql.push_str(" DEFAULT ");
        sql.push_str(&literal_sql(default));
    }
    if column.ty == ColumnType::Choice && !column.choices.is_empty() {
        let choices = column
            .choices
            .iter()
            .map(|choice| literal_sql(&Literal::Text(choice.clone())))
            .collect::<Vec<_>>()
            .join(", ");
        sql.push_str(&format!(
            " CHECK ({} IN ({choices}))",
            quote_ident(&column.name)
        ));
    }
    if let Some(target) = column.target_table(tables) {
        sql.push_str(&format!(
            " REFERENCES {} (\"id\")",
            quote_ident(&target.physical_name())
        ));
    }
    sql
}

pub fn create_table_sql(table: &TableDef, tables: &[TableDef]) -> String {
    create_table_sql_named(table, &table.physical_name(), tables)
}

fn create_table_sql_named(table: &TableDef, physical_name: &str, tables: &[TableDef]) -> String {
    let mut body = vec![r#""id" INTEGER PRIMARY KEY"#.to_string()];
    body.extend(
        table
            .columns
            .iter()
            .map(|column| column_ddl(column, tables)),
    );
    format!(
        "CREATE TABLE {} (\n  {}\n)",
        quote_ident(physical_name),
        body.join(",\n  ")
    )
}

pub fn add_column_sql(table_physical: &str, column: &ColumnDef, tables: &[TableDef]) -> String {
    format!(
        "ALTER TABLE {} ADD COLUMN {}",
        quote_ident(table_physical),
        column_ddl(column, tables)
    )
}

pub fn rename_column_sql(table_physical: &str, from: &str, to: &str) -> String {
    format!(
        "ALTER TABLE {} RENAME COLUMN {} TO {}",
        quote_ident(table_physical),
        quote_ident(from),
        quote_ident(to)
    )
}

pub fn rename_table_sql(from: &str, to: &str) -> String {
    format!(
        "ALTER TABLE {} RENAME TO {}",
        quote_ident(from),
        quote_ident(to)
    )
}

/// Statements that replace each value of `column` by the id of the row of
/// `target` that has it in `key`, first adding rows for values not found.
pub fn link_statements(table: &str, column: &str, target: &str, key: &str) -> [String; 2] {
    let [table, column, target, key] = [table, column, target, key].map(quote_ident);
    [
        format!(
            "INSERT INTO {target} ({key}) SELECT {column} FROM {table}
             WHERE {column} IS NOT NULL
               AND {column} NOT IN (SELECT {key} FROM {target} WHERE {key} IS NOT NULL)
             GROUP BY {column} ORDER BY MIN(\"id\")"
        ),
        format!(
            "UPDATE {table} SET {column} = x.\"id\" FROM {target} AS x
             WHERE x.{key} = {table}.{column}"
        ),
    ]
}

/// Statements that rebuild a table in place while keeping the rows that are
/// still representable.
///
/// SQLite cannot drop columns reliably or change a column type, so the table
/// is recreated and the common columns are copied. Anything the new definition
/// no longer has is left behind; anything new gets its default or NULL.
///
/// `old` supplies the source column names. The source *table* is addressed by
/// the new physical name because a table rename, when needed, runs first.
pub fn rebuild_statements(new: &TableDef, old: &TableDef, tables: &[TableDef]) -> Vec<String> {
    let physical = new.physical_name();
    let temp = format!("{physical}__new");

    let mut targets = vec![quote_ident("id")];
    let mut sources = vec![quote_ident("id")];
    for column in &new.columns {
        targets.push(quote_ident(&column.name));
        let source = match old.matching_column(column) {
            Some(old_column) => quote_ident(&old_column.name),
            None => match &column.default {
                Some(default) => literal_sql(default),
                None => "NULL".to_string(),
            },
        };
        sources.push(source);
    }

    vec![
        format!("DROP TABLE IF EXISTS {}", quote_ident(&temp)),
        create_table_sql_named(new, &temp, tables),
        format!(
            "INSERT INTO {} ({}) SELECT {} FROM {}",
            quote_ident(&temp),
            targets.join(", "),
            sources.join(", "),
            quote_ident(&physical)
        ),
        format!("DROP TABLE {}", quote_ident(&physical)),
        rename_table_sql(&temp, &physical),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_identifiers_and_literals() {
        assert_eq!(quote_ident(r#"we"ird"#), r#""we""ird""#);
        assert_eq!(literal_sql(&Literal::Text("it's".into())), "'it''s'");
        assert_eq!(literal_sql(&Literal::Bool(true)), "1");
        assert_eq!(literal_sql(&Literal::Real(1.5)), "1.5");
    }

    #[test]
    fn create_table_has_identity_and_constraints() {
        let table = TableDef::new("tbl_1", "products", "Products")
            .column(ColumnDef::new("col_1", "name", "Name", ColumnType::Text).required())
            .column(
                ColumnDef::new("col_2", "unit", "Unit", ColumnType::Choice)
                    .choices(&["piece", "kg"])
                    .default(Literal::Text("piece".into())),
            );
        let sql = create_table_sql(&table, &[]);
        assert!(sql.starts_with(r#"CREATE TABLE "t_products" ("#));
        assert!(sql.contains(r#""id" INTEGER PRIMARY KEY"#));
        assert!(sql.contains(r#""name" TEXT NOT NULL"#));
        assert!(sql.contains(r#"CHECK ("unit" IN ('piece', 'kg'))"#));
    }

    #[test]
    fn rebuild_copies_only_matching_columns() {
        let old = TableDef::new("tbl_1", "products", "Products")
            .column(ColumnDef::new("col_1", "name", "Name", ColumnType::Text))
            .column(ColumnDef::new(
                "col_2",
                "legacy",
                "Legacy",
                ColumnType::Text,
            ));
        let new = TableDef::new("tbl_1", "products", "Products")
            .column(ColumnDef::new("col_1", "title", "Title", ColumnType::Text))
            .column(
                ColumnDef::new("col_3", "stock", "Stock", ColumnType::Integer)
                    .default(Literal::Int(0)),
            );
        let statements = rebuild_statements(&new, &old, &[]);
        let insert = &statements[2];
        assert!(insert.contains(r#"("id", "title", "stock")"#));
        assert!(insert.contains(r#"SELECT "id", "name", 0 FROM "t_products""#));
    }
}
