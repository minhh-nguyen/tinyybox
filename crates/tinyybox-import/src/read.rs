use std::path::Path;

use calamine::{open_workbook_auto, Data, ExcelDateTime, Reader};

use crate::{Cell, Error, Result, Sheet};

const MAX_COLUMNS: usize = 500;

/// Load every sheet that contains data.
pub fn read(path: impl AsRef<Path>) -> Result<Vec<Sheet>> {
    let path = path.as_ref();
    let name = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "csv" | "tsv" | "txt" => Ok(vec![to_sheet(name, read_csv(&std::fs::read(path)?)?)?]),
        "xlsx" | "xlsm" | "xls" | "xlsb" | "ods" => {
            let mut sheets = read_workbook(path)?;
            // A lone sheet is usually called "Sheet1"; the file name says more.
            if let [only] = &mut sheets[..] {
                only.name = name;
            }
            Ok(sheets)
        }
        _ => Err(Error::Unsupported),
    }
}

fn read_workbook(path: &Path) -> Result<Vec<Sheet>> {
    let mut workbook = open_workbook_auto(path)?;
    let mut sheet_list = Vec::new();
    for sheet_name in workbook.sheet_names() {
        let range = workbook.worksheet_range(&sheet_name)?;
        if range.is_empty() {
            continue;
        }
        let rows = range
            .rows()
            .map(|row| row.iter().map(from_data).collect())
            .collect();
        match to_sheet(sheet_name, rows) {
            Ok(sheet) => sheet_list.push(sheet),
            Err(Error::Empty) => {} // only headings
            Err(error) => return Err(error),
        }
    }

    if !sheet_list.is_empty() {
        Ok(sheet_list)
    } else {
        Err(Error::Empty)
    }
}

fn read_csv(bytes: &[u8]) -> Result<Vec<Vec<Cell>>> {
    // Excel still writes CSV in the local Windows code page by default.
    let encoding = match encoding_rs::Encoding::for_bom(bytes) {
        Some((encoding, _)) => encoding,
        None if std::str::from_utf8(bytes).is_ok() => encoding_rs::UTF_8,
        None => encoding_rs::WINDOWS_1252,
    };
    let (text, _, _) = encoding.decode(bytes);
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(delimiter(&text))
        .from_reader(text.as_bytes());
    let mut rows = Vec::new();
    for record in reader.records() {
        rows.push(
            record?
                .iter()
                .map(|field| text_cell(field.to_string()))
                .collect(),
        );
    }
    Ok(rows)
}

/// The most common separator in the first line, ignoring quoted text.
fn delimiter(text: &str) -> u8 {
    let line = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("");
    let mut counts = [(b',', 0), (b';', 0), (b'\t', 0)];
    let mut quoted = false;
    for byte in line.bytes() {
        if byte == b'"' {
            quoted = !quoted;
        } else if !quoted {
            for (candidate, count) in &mut counts {
                if *candidate == byte {
                    *count += 1;
                }
            }
        }
    }
    let mut best = counts[0];
    for candidate in counts {
        if candidate.1 > best.1 {
            best = candidate;
        }
    }
    best.0
}

fn to_sheet(name: String, rows: Vec<Vec<Cell>>) -> Result<Sheet> {
    let mut rows = rows
        .into_iter()
        .filter(|row| row.iter().any(|cell| *cell != Cell::Empty));
    let header_row = rows.next().ok_or(Error::Empty)?;
    let mut rows: Vec<Vec<Cell>> = rows.collect();
    if rows.is_empty() {
        return Err(Error::Empty);
    }

    let width = rows
        .iter()
        .map(Vec::len)
        .chain([header_row.len()])
        .max()
        .unwrap_or(0);
    let mut headers: Vec<String> = header_row
        .iter()
        .map(|cell| cell.display().trim().to_string())
        .collect();
    headers.resize(width, String::new());
    for row in &mut rows {
        row.resize(width, Cell::Empty);
    }

    let used: Vec<bool> = (0..width)
        .map(|i| !headers[i].is_empty() || rows.iter().any(|row| row[i] != Cell::Empty))
        .collect();
    let keep = |index: usize| used[index];
    headers = headers
        .into_iter()
        .enumerate()
        .filter(|(i, _)| keep(*i))
        .map(|(i, label)| {
            if label.is_empty() {
                format!("Column {}", i + 1)
            } else {
                label
            }
        })
        .collect();
    for row in &mut rows {
        let mut index = 0;
        row.retain(|_| {
            index += 1;
            keep(index - 1)
        });
    }
    if headers.len() > MAX_COLUMNS {
        return Err(Error::TooWide(MAX_COLUMNS));
    }
    Ok(Sheet {
        name,
        headers,
        rows,
    })
}

fn text_cell(text: String) -> Cell {
    if text.trim().is_empty() {
        Cell::Empty
    } else {
        Cell::Text(text)
    }
}

fn from_data(data: &Data) -> Cell {
    match data {
        Data::Empty => Cell::Empty,
        Data::Int(value) => Cell::Number(*value as f64),
        Data::Float(value) => Cell::Number(*value),
        Data::Bool(value) => Cell::Bool(*value),
        Data::String(text) => text_cell(text.clone()),
        Data::DateTime(value) => from_excel_date(value),
        Data::DateTimeIso(text) => match text.len() {
            10 if text.is_ascii() => Cell::Date(text.clone()),
            19.. if text.is_ascii() => Cell::Datetime(text.chars().take(19).collect()),
            _ => text_cell(text.clone()),
        },
        Data::DurationIso(text) => text_cell(text.clone()),
        Data::Error(error) => Cell::Text(error.to_string()),
    }
}

fn from_excel_date(value: &ExcelDateTime) -> Cell {
    // A duration, or a time of day without a date.
    if value.is_duration() || value.as_f64() < 1.0 {
        let seconds = (value.as_f64() * 86_400.0).round() as i64;
        return Cell::Text(format!(
            "{:02}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        ));
    }
    let (year, month, day, hour, minute, second, _) = value.to_ymd_hms_milli();
    let date = format!("{year:04}-{month:02}-{day:02}");
    if (hour, minute, second) == (0, 0, 0) {
        Cell::Date(date)
    } else {
        Cell::Datetime(format!("{date}T{hour:02}:{minute:02}:{second:02}"))
    }
}

impl Cell {
    /// The cell as text, the way it would be kept in a text column.
    pub fn display(&self) -> String {
        match self {
            Cell::Empty => String::new(),
            Cell::Text(text) | Cell::Date(text) | Cell::Datetime(text) => text.clone(),
            Cell::Number(value) => value.to_string(),
            Cell::Bool(value) => value.to_string(),
        }
    }
}
