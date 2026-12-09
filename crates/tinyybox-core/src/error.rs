use std::path::PathBuf;

/// Anything that can go wrong while opening, validating or migrating a file.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),

    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),

    /// A definition is malformed: bad name, duplicate id, wrong default type.
    #[error("invalid definition: {0}")]
    Invalid(String),

    /// The file exists but was not created by tinyybox.
    #[error("{} is not a tinyybox file", .path.display())]
    NotTinyybox { path: PathBuf },

    #[error("file uses format version {found}, but this build supports up to {supported}")]
    UnsupportedFormat { found: u32, supported: u32 },

    /// The change would delete or reinterpret user data and the caller did not
    /// opt in.
    #[error("this change is destructive and was not allowed:\n  - {}", .0.join("\n  - "))]
    Destructive(Vec<String>),

    /// A cell value does not fit its column.
    #[error("{column} {reason}")]
    Value { column: String, reason: String },

    #[error("record {id} in `{table}` does not exist")]
    RecordNotFound { table: String, id: i64 },

    /// The record cannot be deleted because others link to it.
    #[error("this record is still used by {count} other record(s)")]
    InUse { count: usize },

    /// Two columns cannot be linked. The message is meant for the user.
    #[error("{0}")]
    Link(String),

    /// The physical schema no longer matches the stored definitions.
    #[error("schema drift detected:\n  - {}", .0.join("\n  - "))]
    Drift(Vec<String>),
}

pub type Result<T> = std::result::Result<T, Error>;
