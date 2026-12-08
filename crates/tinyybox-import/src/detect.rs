//! Working out what a column holds. The rule throughout: a column only becomes
//! something other than text when every value can be read in exactly one way.

use std::collections::HashSet;

use tinyybox_core::{ColumnType, Literal};

use crate::{Cell, Preview, PreviewColumn, Sheet};

const SAMPLE_ROWS: usize = 5;
/// Larger numbers lose digits in a floating point cell, and are usually codes.
const MAX_DIGITS: usize = 15;

const MONEY_WORDS: &[&str] = &[
    "price", "total", "amount", "cost", "revenue", "preis", "betrag", "summe", "gesamt", "kosten",
    "umsatz",
];
const COUNT_WORDS: &[&str] = &["quantity", "qty", "count", "number", "menge", "anzahl"];
const LIST_WORDS: &[&str] = &[
    "customer",
    "client",
    "product",
    "item",
    "supplier",
    "vendor",
    "category",
    "employee",
    "kunde",
    "produkt",
    "artikel",
    "lieferant",
    "kategorie",
    "mitarbeiter",
];
const DETAIL_WORDS: &[&str] = &[
    "id", "no", "nr", "number", "nummer", "email", "mail", "phone", "telefon", "address",
    "adresse", "note", "notes",
];

/// Suggest how to import the sheets of a file.
pub fn preview(sheets: &[Sheet]) -> Vec<Preview> {
    sheets
        .iter()
        .map(|sheet| preview_sheet(sheet, sheets))
        .collect()
}

fn preview_sheet(sheet: &Sheet, sheets: &[Sheet]) -> Preview {
    let readings: Vec<Reading> = (0..sheet.headers.len())
        .map(|index| Reading::detect(sheet, index))
        .collect();
    let columns = sheet
        .headers
        .iter()
        .zip(&readings)
        .enumerate()
        .map(|(index, (label, reading))| {
            let can_own_list = reading.ty == ColumnType::Text;
            let link = can_own_list
                .then(|| find_link(sheet, index, sheets))
                .flatten();
            PreviewColumn {
                label: label.clone(),
                ty: reading.ty,
                own_list: link.is_some()
                    || can_own_list
                        && has_word(label, LIST_WORDS)
                        && !has_word(label, DETAIL_WORDS)
                        && repeats(sheet, index),
                can_own_list,
                link,
            }
        })
        .collect();
    let sample = sheet
        .rows
        .iter()
        .take(SAMPLE_ROWS)
        .map(|row| {
            row.iter()
                .zip(&readings)
                .map(|(cell, reading)| match reading.read(cell) {
                    None => String::new(),
                    Some(Literal::Int(v)) if reading.ty == ColumnType::Money => {
                        format!("{:.2}", v as f64 / 100.0)
                    }
                    Some(Literal::Int(v)) => v.to_string(),
                    Some(Literal::Real(v)) => v.to_string(),
                    Some(Literal::Bool(v)) => if v { "Yes" } else { "No" }.to_string(),
                    Some(Literal::Text(v)) => v,
                })
                .collect()
        })
        .collect();
    Preview {
        list_name: sheet.name.clone(),
        columns,
        sample,
        row_count: sheet.rows.len(),
    }
}

/// The position of another sheet that lists the values of this column.
fn find_link(sheet: &Sheet, index: usize, sheets: &[Sheet]) -> Option<usize> {
    // Two sheets that both list customers must not link to each other.
    if index == 0 && listed_names(sheet).is_some() {
        return None;
    }
    let values = texts(sheet, index);
    sheets.iter().position(|other| {
        !std::ptr::eq(other, sheet)
            && listed_names(other).is_some_and(|names| {
                let shared = values.intersection(&names).count();
                shared > 0 && shared * 2 >= values.len().min(names.len())
            })
    })
}

/// The first column of a sheet, if it names each row differently.
// shortcut: first column only, look further once real files put an id there.
fn listed_names(sheet: &Sheet) -> Option<HashSet<String>> {
    let is_list = Reading::detect(sheet, 0).ty == ColumnType::Text && !repeats(sheet, 0);
    is_list.then(|| texts(sheet, 0))
}

fn texts(sheet: &Sheet, index: usize) -> HashSet<String> {
    cells(sheet, index)
        .map(|cell| cell.display().trim().to_string())
        .collect()
}

fn has_word(label: &str, words: &[&str]) -> bool {
    label
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| {
            words.contains(&word) || word.strip_suffix('s').is_some_and(|w| words.contains(&w))
        })
}

fn repeats(sheet: &Sheet, index: usize) -> bool {
    let mut seen = HashSet::new();
    cells(sheet, index).any(|cell| !seen.insert(cell.display().trim().to_lowercase()))
}

/// The non-empty cells of a column.
fn cells(sheet: &Sheet, index: usize) -> impl Iterator<Item = &Cell> {
    sheet
        .rows
        .iter()
        .filter_map(move |row| row.get(index))
        .filter(|cell| **cell != Cell::Empty)
}

/// How to read the cells of one column.
pub(crate) struct Reading {
    pub ty: ColumnType,
    number: NumberStyle,
    date: DateStyle,
}

#[derive(Clone, Copy)]
enum NumberStyle {
    /// `1,234.50`
    Point,
    /// `1.234,50`
    Comma,
}

#[derive(Clone, Copy)]
enum DateStyle {
    /// `2026-12-31`
    Iso,
    /// `31.12.2026`
    Dots,
    /// `31/12/2026`
    DayFirst,
    /// `12/31/2026`
    MonthFirst,
}

impl Reading {
    pub fn detect(sheet: &Sheet, index: usize) -> Self {
        let mut reading = Reading {
            ty: ColumnType::Text,
            number: NumberStyle::Point,
            date: DateStyle::Iso,
        };
        let cells: Vec<&Cell> = cells(sheet, index).collect();
        if cells.is_empty() {
            return reading;
        }
        let label = sheet.headers.get(index).map_or("", String::as_str);
        let money_label = has_word(label, MONEY_WORDS) && !has_word(label, COUNT_WORDS);

        if cells.iter().all(|c| matches!(c, Cell::Bool(_))) {
            reading.ty = ColumnType::Bool;
        } else if cells.iter().all(|c| matches!(c, Cell::Date(_))) {
            reading.ty = ColumnType::Date;
        } else if cells
            .iter()
            .all(|c| matches!(c, Cell::Date(_) | Cell::Datetime(_)))
        {
            reading.ty = ColumnType::Datetime;
        } else if let Some(numbers) = all(&cells, |c| match c {
            Cell::Number(v) => Some(*v),
            _ => None,
        }) {
            reading.ty = number_type(&numbers, money_label).unwrap_or(ColumnType::Text);
        } else if let Some(texts) = all(&cells, |c| match c {
            Cell::Text(text) => Some(text.trim()),
            _ => None,
        }) {
            if let Some(date) = date_style(&texts) {
                reading.ty = ColumnType::Date;
                reading.date = date;
            } else if let Some((style, ty)) = number_style(&texts, money_label) {
                reading.ty = ty;
                reading.number = style;
            }
        }
        reading
    }

    /// The value to store for a cell of this column.
    pub fn read(&self, cell: &Cell) -> Option<Literal> {
        if *cell == Cell::Empty {
            return None;
        }
        let number = || match cell {
            Cell::Number(value) => Some(*value),
            Cell::Text(text) => parse_number(strip_currency(text.trim()).1, self.number),
            _ => None,
        };
        match (self.ty, cell) {
            (ColumnType::Integer, _) => number().map(|v| Literal::Int(v as i64)),
            (ColumnType::Money, _) => number().map(|v| Literal::Int((v * 100.0).round() as i64)),
            (ColumnType::Real, _) => number().map(Literal::Real),
            (ColumnType::Bool, Cell::Bool(value)) => Some(Literal::Bool(*value)),
            (ColumnType::Datetime, Cell::Date(date)) => {
                Some(Literal::Text(format!("{date}T00:00:00")))
            }
            (ColumnType::Date, Cell::Text(text)) => {
                parse_date(text.trim(), self.date).map(Literal::Text)
            }
            _ => Some(Literal::Text(cell.display())),
        }
    }
}

fn all<'a, T>(cells: &[&'a Cell], f: impl Fn(&'a Cell) -> Option<T>) -> Option<Vec<T>> {
    cells.iter().map(|cell| f(cell)).collect()
}

fn number_type(numbers: &[f64], money: bool) -> Option<ColumnType> {
    if numbers.iter().any(|v| !v.is_finite() || v.abs() >= 1e15) {
        return None;
    }
    let cents = |v: &f64| (v * 100.0 - (v * 100.0).round()).abs() < 1e-6;
    Some(if money && numbers.iter().all(cents) {
        ColumnType::Money
    } else if numbers.iter().all(|v| v.fract() == 0.0) {
        ColumnType::Integer
    } else {
        ColumnType::Real
    })
}

fn number_style(texts: &[&str], money_label: bool) -> Option<(NumberStyle, ColumnType)> {
    let stripped: Vec<(Option<&str>, &str)> = texts.iter().map(|t| strip_currency(t)).collect();
    let currencies: HashSet<&str> = stripped.iter().filter_map(|(c, _)| *c).collect();
    if currencies.len() > 1 {
        return None;
    }
    let parse = |style| -> Option<Vec<f64>> {
        stripped
            .iter()
            .map(|(_, text)| parse_number(text, style))
            .collect()
    };
    let (style, numbers) = match (parse(NumberStyle::Point), parse(NumberStyle::Comma)) {
        (Some(point), Some(comma)) if point == comma => (NumberStyle::Point, point),
        (Some(point), None) => (NumberStyle::Point, point),
        (None, Some(comma)) => (NumberStyle::Comma, comma),
        _ => return None,
    };
    let ty = number_type(&numbers, money_label || !currencies.is_empty())?;
    // Only a money column may drop the currency sign.
    (currencies.is_empty() || ty == ColumnType::Money).then_some((style, ty))
}

fn strip_currency(text: &str) -> (Option<&'static str>, &str) {
    for sign in ["€", "$", "£", "EUR", "USD", "GBP"] {
        if let Some(rest) = text.strip_prefix(sign).or_else(|| text.strip_suffix(sign)) {
            return (Some(sign), rest.trim());
        }
    }
    (None, text)
}

fn parse_number(text: &str, style: NumberStyle) -> Option<f64> {
    let (group, point) = match style {
        NumberStyle::Point => (',', '.'),
        NumberStyle::Comma => ('.', ','),
    };
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    let (whole, fraction) = match unsigned.split_once(point) {
        Some((whole, fraction)) if !fraction.is_empty() => (whole, fraction),
        Some(_) => return None,
        None => (unsigned, ""),
    };
    let groups: Vec<&str> = whole.split(group).collect();
    let well_grouped = groups.len() == 1
        || groups
            .iter()
            .enumerate()
            .all(|(i, g)| g.len() == 3 || (i == 0 && (1..=3).contains(&g.len())));
    let digits = groups.concat();
    let all_digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    // A leading zero means a code such as a postcode, not a quantity.
    if !well_grouped
        || digits.is_empty()
        || !all_digits(&digits)
        || !all_digits(fraction)
        || (digits.len() > 1 && digits.starts_with('0'))
        || digits.len() + fraction.len() > MAX_DIGITS
    {
        return None;
    }
    let sign = if unsigned.len() < text.len() { "-" } else { "" };
    format!("{sign}{digits}.{fraction}0").parse().ok()
}

fn date_style(texts: &[&str]) -> Option<DateStyle> {
    let fits = |style| texts.iter().all(|text| parse_date(text, style).is_some());
    if fits(DateStyle::Iso) {
        return Some(DateStyle::Iso);
    }
    if fits(DateStyle::Dots) {
        return Some(DateStyle::Dots);
    }
    match (fits(DateStyle::DayFirst), fits(DateStyle::MonthFirst)) {
        (true, false) => Some(DateStyle::DayFirst),
        (false, true) => Some(DateStyle::MonthFirst),
        _ => None,
    }
}

fn parse_date(text: &str, style: DateStyle) -> Option<String> {
    let separator = match style {
        DateStyle::Iso => '-',
        DateStyle::Dots => '.',
        DateStyle::DayFirst | DateStyle::MonthFirst => '/',
    };
    let parts: Vec<&str> = text.split(separator).collect();
    let [a, b, c] = parts[..] else { return None };
    let (year, month, day) = match style {
        DateStyle::Iso => (a, b, c),
        DateStyle::Dots | DateStyle::DayFirst => (c, b, a),
        DateStyle::MonthFirst => (c, a, b),
    };
    let digits = |s: &str, sizes: std::ops::RangeInclusive<usize>| {
        sizes.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
    };
    if !digits(year, 4..=4) || !digits(month, 1..=2) || !digits(day, 1..=2) {
        return None;
    }
    let (year, month, day): (u32, u32, u32) =
        (year.parse().ok()?, month.parse().ok()?, day.parse().ok()?);
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let last = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    (1..=last)
        .contains(&day)
        .then(|| format!("{year:04}-{month:02}-{day:02}"))
}
