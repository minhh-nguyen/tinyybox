use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// Version of the on-disk format. Bumped when the meaning of a file changes.
pub const FORMAT_VERSION: u32 = 2;

/// The whole project definition, as stored in a definition file and mirrored
/// into `_tybx_objects`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    #[serde(default = "default_format")]
    pub format: u32,
    pub name: String,
    #[serde(default)]
    pub tables: Vec<TableDef>,
}

fn default_format() -> u32 {
    FORMAT_VERSION
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableDef {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub columns: Vec<ColumnDef>,
}

/// Types are logical, not SQLite storage classes. A `date` is text on disk,
/// but the editor knows to show a date picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColumnType {
    Text,
    Integer,
    Real,
    Date,
    Datetime,
    Bool,
    Choice,
    /// An amount in integer cents, shown with two decimals.
    Money,
    /// The id of a record in the table named by [`ColumnDef::target`].
    Link,
}

impl ColumnType {
    /// The declared type used in `CREATE TABLE`. SQLite does not enforce it,
    /// but it keeps the file readable in any SQLite browser.
    pub fn sql_type(self) -> &'static str {
        match self {
            ColumnType::Text | ColumnType::Date | ColumnType::Datetime | ColumnType::Choice => {
                "TEXT"
            }
            ColumnType::Integer | ColumnType::Bool | ColumnType::Money | ColumnType::Link => {
                "INTEGER"
            }
            ColumnType::Real => "REAL",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ColumnType::Text => "text",
            ColumnType::Integer => "integer",
            ColumnType::Real => "real",
            ColumnType::Date => "date",
            ColumnType::Datetime => "datetime",
            ColumnType::Bool => "bool",
            ColumnType::Choice => "choice",
            ColumnType::Money => "money",
            ColumnType::Link => "link",
        }
    }
}

/// A constant value used for column defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Literal {
    Bool(bool),
    Int(i64),
    Real(f64),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColumnDef {
    /// Stable identity. Forms reference this, never the physical name, so a
    /// rename never breaks a form.
    pub id: String,
    /// Physical SQLite column name.
    pub name: String,
    #[serde(default)]
    pub label: String,
    #[serde(rename = "type")]
    pub ty: ColumnType,
    #[serde(default)]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Literal>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    /// For link columns, the id of the table linked to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
}

impl ColumnDef {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        label: impl Into<String>,
        ty: ColumnType,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            label: label.into(),
            ty,
            required: false,
            default: None,
            choices: Vec::new(),
            target: None,
        }
    }

    pub fn links_to(mut self, table_id: impl Into<String>) -> Self {
        self.target = Some(table_id.into());
        self
    }

    /// The table a link column points at, looked up in `tables`.
    pub(crate) fn target_table<'a>(&self, tables: &'a [TableDef]) -> Option<&'a TableDef> {
        let id = self.target.as_ref()?;
        tables.iter().find(|table| &table.id == id)
    }

    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }

    pub fn default(mut self, value: Literal) -> Self {
        self.default = Some(value);
        self
    }

    pub fn choices(mut self, choices: &[&str]) -> Self {
        self.choices = choices.iter().map(|c| c.to_string()).collect();
        self
    }

    pub fn display_label(&self) -> &str {
        if self.label.is_empty() {
            &self.name
        } else {
            &self.label
        }
    }
}

impl TableDef {
    pub fn new(id: impl Into<String>, name: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            label: label.into(),
            columns: Vec::new(),
        }
    }

    pub fn column(mut self, column: ColumnDef) -> Self {
        self.columns.push(column);
        self
    }

    /// Physical table name. Underscore prefix is reserved for metadata, so
    /// user tables can never collide with `_tybx_*`.
    pub fn physical_name(&self) -> String {
        format!("t_{}", self.name)
    }

    pub fn display_label(&self) -> &str {
        if self.label.is_empty() {
            &self.name
        } else {
            &self.label
        }
    }

    /// Find the column that corresponds to `other`, matching on the stable id
    /// first and falling back to the physical name. The fallback keeps
    /// hand-edited definition files working when an id was changed.
    pub fn matching_column(&self, other: &ColumnDef) -> Option<&ColumnDef> {
        self.columns
            .iter()
            .find(|c| c.id == other.id)
            .or_else(|| self.columns.iter().find(|c| c.name == other.name))
    }
}

impl Project {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            format: FORMAT_VERSION,
            name: name.into(),
            tables: Vec::new(),
        }
    }

    pub fn table(mut self, table: TableDef) -> Self {
        self.tables.push(table);
        self
    }

    /// Reject anything the storage layer cannot represent safely. Called
    /// before planning, so bad input never reaches the database.
    pub fn validate(&self) -> Result<()> {
        if self.format == 0 || self.format > FORMAT_VERSION {
            return Err(Error::UnsupportedFormat {
                found: self.format,
                supported: FORMAT_VERSION,
            });
        }
        if self.name.trim().is_empty() {
            return Err(Error::Invalid("project name is empty".into()));
        }
        if self.name.chars().count() > 100 {
            return Err(Error::Invalid(
                "project name is longer than 100 characters".into(),
            ));
        }

        let mut table_ids = HashSet::new();
        let mut table_names = HashSet::new();
        let mut column_ids = HashSet::new();

        for table in &self.tables {
            validate_id(&table.id, "table")?;
            if !table_ids.insert(&table.id) {
                return Err(Error::Invalid(format!("duplicate table id `{}`", table.id)));
            }
            if !is_valid_name(&table.name) {
                return Err(Error::Invalid(format!(
                    "table name `{}` must be lowercase letters, digits and underscores, start with a letter, and contain no `__`",
                    table.name
                )));
            }
            if !table_names.insert(&table.name) {
                return Err(Error::Invalid(format!(
                    "duplicate table name `{}`",
                    table.name
                )));
            }
            if table.columns.is_empty() {
                return Err(Error::Invalid(format!(
                    "table `{}` has no columns",
                    table.name
                )));
            }

            let mut names = HashSet::new();
            for column in &table.columns {
                validate_id(&column.id, "column")?;
                if !column_ids.insert(&column.id) {
                    return Err(Error::Invalid(format!(
                        "duplicate column id `{}`; column ids must be unique across the project",
                        column.id
                    )));
                }
                if !is_valid_name(&column.name) {
                    return Err(Error::Invalid(format!(
                        "column `{}` in table `{}`: names must be lowercase letters, digits and underscores, start with a letter, and contain no `__`",
                        column.name, table.name
                    )));
                }
                if column.name == "id" {
                    return Err(Error::Invalid(format!(
                        "table `{}`: `id` is reserved for the row identity column",
                        table.name
                    )));
                }
                if !names.insert(&column.name) {
                    return Err(Error::Invalid(format!(
                        "duplicate column `{}` in table `{}`",
                        column.name, table.name
                    )));
                }
                validate_column(table, column)?;
                let is_link = column.ty == ColumnType::Link;
                if is_link != column.target.is_some()
                    || is_link != column.target_table(&self.tables).is_some()
                {
                    return Err(Error::Invalid(format!(
                        "column `{}` in table `{}`: link columns, and only those, need the id of an existing table as `target`",
                        column.name, table.name
                    )));
                }
            }
        }

        Ok(())
    }
}

fn validate_column(table: &TableDef, column: &ColumnDef) -> Result<()> {
    let where_ = format!("table `{}`, column `{}`", table.name, column.name);

    match column.ty {
        ColumnType::Choice => {
            if column.choices.is_empty() {
                return Err(Error::Invalid(format!(
                    "{where_}: a choice column needs at least one choice"
                )));
            }
            let mut seen = HashSet::new();
            for choice in &column.choices {
                if choice.is_empty() {
                    return Err(Error::Invalid(format!("{where_}: empty choice")));
                }
                if choice.contains('\0') {
                    return Err(Error::Invalid(format!(
                        "{where_}: choice contains a NUL byte"
                    )));
                }
                if !seen.insert(choice) {
                    return Err(Error::Invalid(format!(
                        "{where_}: duplicate choice `{choice}`"
                    )));
                }
            }
        }
        _ => {
            if !column.choices.is_empty() {
                return Err(Error::Invalid(format!(
                    "{where_}: only choice columns may declare choices"
                )));
            }
        }
    }

    if let Some(default) = &column.default {
        if column.ty == ColumnType::Link || !value_fits(column, default) {
            return Err(Error::Invalid(format!(
                "{where_}: default value {:?} does not fit type `{}`",
                default,
                column.ty.as_str()
            )));
        }
    }

    Ok(())
}

/// Whether a constant can be stored in a column.
pub(crate) fn value_fits(column: &ColumnDef, value: &Literal) -> bool {
    match (column.ty, value) {
        (ColumnType::Text, Literal::Text(_)) => true,
        (ColumnType::Date, Literal::Text(s)) => looks_like_date(s),
        (ColumnType::Datetime, Literal::Text(s)) => looks_like_datetime(s),
        (ColumnType::Integer | ColumnType::Money | ColumnType::Link, Literal::Int(_)) => true,
        (ColumnType::Real, Literal::Int(_)) => true,
        (ColumnType::Real, Literal::Real(v)) => v.is_finite(),
        (ColumnType::Bool, Literal::Bool(_)) => true,
        (ColumnType::Choice, Literal::Text(s)) => column.choices.iter().any(|c| c == s),
        _ => false,
    }
}

fn validate_id(id: &str, what: &str) -> Result<()> {
    let ok = !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !ok {
        return Err(Error::Invalid(format!(
            "{what} id `{id}` must be 1-64 characters of letters, digits, `_` or `-`"
        )));
    }
    Ok(())
}

/// Lowercase snake case, no reserved prefixes, no double underscore (used to
/// mark migration temporaries).
fn is_valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() {
        return false;
    }
    if name.len() > 60 || name.contains("__") || name.starts_with("sqlite_") {
        return false;
    }
    name.chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn looks_like_date(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    if !bytes
        .iter()
        .enumerate()
        .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
    {
        return false;
    }
    let month: u32 = s[5..7].parse().unwrap_or(0);
    let day: u32 = s[8..10].parse().unwrap_or(0);
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

fn looks_like_datetime(s: &str) -> bool {
    // Byte offsets below are only safe to slice at in ASCII.
    if s.len() < 16 || !s.is_ascii() {
        return false;
    }
    if !looks_like_date(&s[..10]) {
        return false;
    }
    let separator = s.as_bytes()[10];
    if separator != b'T' && separator != b' ' {
        return false;
    }
    let time = &s[11..];
    let mut parts = time.split(':');
    let (Some(hh), Some(mm)) = (parts.next(), parts.next()) else {
        return false;
    };
    let Ok(hour) = hh.parse::<u32>() else {
        return false;
    };
    let Ok(minute) = mm.parse::<u32>() else {
        return false;
    };
    hour <= 23 && minute <= 59
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shop() -> Project {
        Project::new("Corner Shop").table(
            TableDef::new("tbl_1", "products", "Products")
                .column(ColumnDef::new("col_1", "name", "Name", ColumnType::Text).required())
                .column(
                    ColumnDef::new("col_2", "unit", "Unit", ColumnType::Choice)
                        .choices(&["piece", "kg"]),
                ),
        )
    }

    #[test]
    fn accepts_a_reasonable_project() {
        shop().validate().unwrap();
    }

    #[test]
    fn rejects_uppercase_and_reserved_names() {
        let mut p = shop();
        p.tables[0].columns[0].name = "Name".into();
        assert!(p.validate().is_err());

        let mut p = shop();
        p.tables[0].columns[0].name = "id".into();
        assert!(p.validate().is_err());

        let mut p = shop();
        p.tables[0].columns[0].name = "a__b".into();
        assert!(p.validate().is_err());
    }

    #[test]
    fn rejects_wrong_default_type() {
        let mut p = shop();
        p.tables[0].columns[1].default = Some(Literal::Int(3));
        assert!(p.validate().is_err());
    }

    #[test]
    fn rejects_default_outside_choices() {
        let mut p = shop();
        p.tables[0].columns[1].default = Some(Literal::Text("litre".into()));
        assert!(p.validate().is_err());
    }

    #[test]
    fn rejects_duplicate_ids_across_tables() {
        let mut p = shop();
        let mut second = TableDef::new("tbl_2", "orders", "Orders");
        second.columns.push(ColumnDef::new(
            "col_1",
            "total",
            "Total",
            ColumnType::Integer,
        ));
        p.tables.push(second);
        assert!(p.validate().is_err());
    }

    #[test]
    fn date_defaults_are_checked() {
        assert!(looks_like_date("2026-02-28"));
        assert!(looks_like_datetime("2026-02-28T09:30"));
        assert!(!looks_like_date("2026-13-01"));
        assert!(!looks_like_datetime("2026-02-28"));
    }

    #[test]
    fn rejects_unknown_format_versions() {
        let mut p = shop();
        p.format = 0;
        assert!(p.validate().is_err());
        p.format = FORMAT_VERSION + 1;
        assert!(p.validate().is_err());
    }
}
