//! Turns a spreadsheet into tinyybox lists.
//!
//! [`read`] loads a file, [`preview`] suggests how to import it, and [`build`]
//! produces the project and records for `Store::apply_with_records`. Nothing
//! here writes to a file.

mod build;
mod detect;
mod read;

use serde::{Deserialize, Serialize};
use tinyybox_core::ColumnType;

pub use build::build;
pub use detect::preview;
pub use read::read;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot read the file: {0}")]
    Io(#[from] std::io::Error),

    #[error("cannot read the spreadsheet: {0}")]
    Spreadsheet(#[from] calamine::Error),

    #[error("cannot read the CSV file: {0}")]
    Csv(#[from] csv::Error),

    #[error("this kind of file is not supported; use an Excel, OpenDocument or CSV file")]
    Unsupported,

    #[error("the spreadsheet has no rows below its headings")]
    Empty,

    #[error("the spreadsheet has more than {0} columns")]
    TooWide(usize),

    /// The choices do not describe the sheet they are applied to.
    #[error("{0}")]
    Choices(String),
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Empty,
    Text(String),
    Number(f64),
    Bool(bool),
    /// `YYYY-MM-DD`
    Date(String),
    /// `YYYY-MM-DDTHH:MM:SS`
    Datetime(String),
}

/// One table of cells. Every row is as long as `headers`.
#[derive(Debug, Clone)]
pub struct Sheet {
    pub name: String,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Preview {
    pub list_name: String,
    pub columns: Vec<PreviewColumn>,
    /// The first few rows, as they will appear.
    pub sample: Vec<Vec<String>>,
    pub row_count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct PreviewColumn {
    pub label: String,
    #[serde(rename = "type")]
    pub ty: ColumnType,
    /// Suggest keeping these values as a list of their own.
    pub own_list: bool,
    pub can_own_list: bool,
    /// The sheet that already lists these values, by position.
    pub link: Option<usize>,
}

/// What the user settled on in the preview, one entry per sheet column.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Choices {
    pub list_name: String,
    pub columns: Vec<ColumnChoice>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnChoice {
    pub label: String,
    pub own_list: bool,
    /// Use this sheet as the list instead of making a new one.
    #[serde(default)]
    pub link: Option<usize>,
}

impl Preview {
    /// Accept every suggestion.
    pub fn choices(&self) -> Choices {
        Choices {
            list_name: self.list_name.clone(),
            columns: self
                .columns
                .iter()
                .map(|column| ColumnChoice {
                    label: column.label.clone(),
                    own_list: column.own_list,
                    link: column.link,
                })
                .collect(),
        }
    }
}
