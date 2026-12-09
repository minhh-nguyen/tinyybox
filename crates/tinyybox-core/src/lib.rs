//! tinyybox storage engine.
//!
//! A `.tybx` file is an ordinary SQLite database. User data lives in real
//! tables (`t_<name>`); the application's own metadata lives in `_tybx_*`
//! tables in the same file, so there is exactly one file to move, copy or
//! back up.

mod diff;
mod error;
mod link;
mod migrate;
mod records;
mod sql;
mod store;
mod types;
mod verify;

pub use diff::{Op, Plan};
pub use error::{Error, Result};
pub use records::{Change, LinkOption, NewRecord, Record, RecordPage, Undo, Values};
pub use store::{Applied, ApplyOptions, Meta, RowSet, Store};
pub use types::{ColumnDef, ColumnType, Literal, Project, TableDef, FORMAT_VERSION};
