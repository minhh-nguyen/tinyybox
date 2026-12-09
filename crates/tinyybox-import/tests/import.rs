use std::path::PathBuf;

use rust_xlsxwriter::{ExcelDateTime, Format, Workbook};
use tempfile::TempDir;
use tinyybox_core::{ApplyOptions, ColumnType, Literal, Store};
use tinyybox_import::{build, preview, read, Error, Preview, Sheet};

fn file(dir: &TempDir, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

/// Read a file that contains exactly one sheet.
fn read_one(path: PathBuf) -> Sheet {
    let mut sheets = read(path).unwrap();
    assert_eq!(sheets.len(), 1);
    sheets.remove(0)
}

fn preview_one(sheet: &Sheet) -> Preview {
    preview(std::slice::from_ref(sheet)).remove(0)
}

fn preview_csv(text: &str) -> Preview {
    let dir = TempDir::new().unwrap();
    preview_one(&read_one(file(&dir, "sales.csv", text.as_bytes())))
}

/// The detected type of a one-column sheet.
fn detect(header: &str, values: &[&str]) -> ColumnType {
    let mut text = format!("{header};x\n");
    for value in values {
        text.push_str(&format!("{value};x\n"));
    }
    preview_csv(&text).columns[0].ty
}

const SALES: &str = "Customer,Product,Total,Date
Anna Schmidt,Coffee,2.50,2026-01-02
A. Schmidt,Coffee,3.00,2026-01-03
Anna Schmidt ,Tea,,2026-01-04
anna schmidt,Coffee,1.00,2026-01-05
";

#[test]
fn imports_a_spreadsheet_as_linked_lists() {
    let dir = TempDir::new().unwrap();
    let sheet = read_one(file(&dir, "sales.csv", SALES.as_bytes()));
    let mut preview = preview_one(&sheet);
    assert_eq!(preview.list_name, "sales");
    assert_eq!(preview.row_count, 4);
    assert_eq!(preview.sample[0][2], "2.50");
    assert!(preview.columns.iter().all(|c| !c.own_list));
    preview.columns[0].own_list = true;
    preview.columns[1].own_list = true;

    let mut store = Store::create(dir.path().join("s.tybx"), "Shop").unwrap();
    let (project, records) = build(
        std::slice::from_ref(&sheet),
        &[Some(preview.choices())],
        &store.project().unwrap(),
    )
    .unwrap();
    store
        .apply_with_records(&project, ApplyOptions::default(), &records)
        .unwrap();
    assert!(store.verify().unwrap().is_empty());

    let tables = store.tables().unwrap();
    let labels: Vec<&str> = tables.iter().map(|t| t.label.as_str()).collect();
    assert_eq!(labels, ["sales", "Customer", "Product"]);
    let sales = store.records(&tables[0].id, "", 100, 0).unwrap();
    assert_eq!(sales.total, 4);
    let customer = &tables[0].columns[0].id;
    let names: Vec<&str> = sales
        .records
        .iter()
        .map(|r| r.labels[customer].as_str())
        .collect();
    assert_eq!(
        names,
        ["Anna Schmidt", "A. Schmidt", "Anna Schmidt", "anna schmidt"]
    );
    let total = &tables[0].columns[2].id;
    assert_eq!(sales.records[0].values[total], Some(Literal::Int(250)));
    assert_eq!(sales.records[2].values[total], None);
    // Spellings are never merged by the import.
    assert_eq!(store.records(&tables[1].id, "", 100, 0).unwrap().total, 3);

    // A second import lands beside the first.
    let (project, records) = build(
        std::slice::from_ref(&sheet),
        &[Some(preview.choices())],
        &store.project().unwrap(),
    )
    .unwrap();
    store
        .apply_with_records(&project, ApplyOptions::default(), &records)
        .unwrap();
    assert!(store.verify().unwrap().is_empty());
    let tables = store.tables().unwrap();
    assert_eq!(tables.len(), 6);
    assert_eq!(tables[4].label, "Customer 2");
}

#[test]
fn reads_excel_files() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("sales.xlsx");
    let mut book = Workbook::new();
    let date = Format::new().set_num_format("yyyy-mm-dd");
    let sheet = book.add_worksheet();
    for (i, header) in ["Name", "Price", "Stock", "Sold", "Active"]
        .iter()
        .enumerate()
    {
        sheet.write(2, i as u16, *header).unwrap();
    }
    sheet.write(3, 0, "Coffee").unwrap();
    sheet.write(3, 1, 2.5).unwrap();
    sheet.write(3, 2, 10).unwrap();
    let day = ExcelDateTime::from_ymd(2026, 12, 8).unwrap();
    sheet.write_with_format(3, 3, &day, &date).unwrap();
    sheet.write(3, 4, true).unwrap();
    book.save(&path).unwrap();

    let preview = preview_one(&read_one(path));
    let types: Vec<ColumnType> = preview.columns.iter().map(|c| c.ty).collect();
    use ColumnType::*;
    assert_eq!(types, [Text, Money, Integer, Date, Bool]);
    assert_eq!(
        preview.sample,
        [["Coffee", "2.50", "10", "2026-12-08", "Yes"]]
    );
}

/// Save a workbook with one column per sheet, the first value being the heading.
fn workbook(dir: &TempDir, sheets: &[(&str, &[&str])]) -> PathBuf {
    let path = dir.path().join("shop.xlsx");
    let mut book = Workbook::new();
    for (name, values) in sheets {
        let sheet = book.add_worksheet().set_name(*name).unwrap();
        for (row, value) in values.iter().enumerate() {
            sheet.write(row as u32, 0, *value).unwrap();
        }
    }
    book.save(&path).unwrap();
    path
}

#[test]
fn reads_every_sheet_that_contains_data() {
    let dir = TempDir::new().unwrap();
    let path = workbook(
        &dir,
        &[
            ("Sales", &["Customer", "Anna", "Bob"]),
            ("Blank", &[]),
            ("Products", &["Product", "Coffee"]),
        ],
    );
    let sheets = read(path).unwrap();
    let found: Vec<(&str, usize)> = sheets
        .iter()
        .map(|sheet| (sheet.name.as_str(), sheet.rows.len()))
        .collect();
    assert_eq!(found, [("Sales", 2), ("Products", 1)]);
}

#[test]
fn a_sheet_with_only_headings_does_not_block_the_others() {
    let dir = TempDir::new().unwrap();
    let path = workbook(
        &dir,
        &[("Sales", &["Customer", "Anna"]), ("Old", &["Customer"])],
    );
    let sheets = read(path).unwrap();
    assert_eq!(sheets.len(), 1);
    // A lone sheet takes the name of its file.
    assert_eq!(sheets[0].name, "shop");
}

#[test]
fn reads_numbers_only_when_they_are_unambiguous() {
    use ColumnType::*;
    assert_eq!(detect("Qty", &["1", "20", "-3"]), Integer);
    assert_eq!(detect("Weight", &["1.5", "2"]), Real);
    assert_eq!(detect("Weight", &["1,5", "2"]), Real);
    assert_eq!(detect("Preis", &["1.234,50", "2,00"]), Money);
    assert_eq!(detect("X", &["€2.50", "3.00 €"]), Money);
    assert_eq!(detect("Total quantity", &["1", "2"]), Integer);

    assert_eq!(detect("X", &["1.234"]), Text, "thousands or decimals?");
    assert_eq!(detect("X", &["€1", "$1"]), Text, "two currencies");
    assert_eq!(detect("Postcode", &["01234", "80331"]), Text);
    assert_eq!(detect("Phone", &["+4915112345678"]), Text);
    assert_eq!(detect("Card", &["1234567890123456"]), Text);
    assert_eq!(detect("X", &["1", "n/a"]), Text);
    assert_eq!(detect("X", &["", ""]), Text);
}

#[test]
fn reads_dates_only_when_they_are_unambiguous() {
    use ColumnType::*;
    assert_eq!(detect("D", &["2026-02-28"]), Date);
    assert_eq!(detect("D", &["1.2.2026", "28.02.2026"]), Date);
    assert_eq!(detect("D", &["03/04/2026", "25/04/2026"]), Date);
    assert_eq!(detect("D", &["03/04/2026"]), Text);
    assert_eq!(detect("D", &["2026-02-30"]), Text);
    let preview = preview_csv("D;x\n03/04/2026;x\n04/25/2026;x\n");
    assert_eq!(preview.sample[0][0], "2026-03-04");
}

#[test]
fn reads_messy_csv_files() {
    let dir = TempDir::new().unwrap();
    // Windows-1252, semicolons, a blank line, short rows, an unnamed column.
    let bytes = b"\nName;;\"a;b\"\nM\xfcller;1\n;;\nJos\xe9;2;x\n";
    let sheet = read_one(file(&dir, "x.CSV", bytes));
    assert_eq!(sheet.headers, ["Name", "Column 2", "a;b"]);
    assert_eq!(sheet.rows.len(), 2);
    assert_eq!(sheet.rows[0][0].display(), "Müller");

    let sheet = read_one(file(&dir, "bom.csv", "\u{feff}Name,x\nA,1\n".as_bytes()));
    assert_eq!(sheet.headers[0], "Name");
}

#[test]
fn accepts_headings_in_any_form() {
    let dir = TempDir::new().unwrap();
    let text = "id,ID,2026,__a__b,Größe,日本,sqlite_x\n1,2,3,4,5,6,7\n";
    let sheet = read_one(file(&dir, "日本.csv", text.as_bytes()));
    let mut store = Store::create(dir.path().join("s.tybx"), "S").unwrap();
    let (project, records) = build(
        std::slice::from_ref(&sheet),
        &[Some(preview_one(&sheet).choices())],
        &store.project().unwrap(),
    )
    .unwrap();
    store
        .apply_with_records(&project, ApplyOptions::default(), &records)
        .unwrap();
    assert_eq!(store.tables().unwrap()[0].columns[4].label, "Größe");
}

#[test]
fn explains_files_it_cannot_import() {
    let dir = TempDir::new().unwrap();
    let empty = read(file(&dir, "a.csv", b"Name,Total\n"));
    assert!(matches!(empty, Err(Error::Empty)));
    assert!(matches!(
        read(file(&dir, "a.pdf", b"x")),
        Err(Error::Unsupported)
    ));
    assert!(read(file(&dir, "a.xlsx", b"not a workbook")).is_err());
}

#[test]
fn links_sheets_that_share_names() {
    let dir = TempDir::new().unwrap();
    // "Zoe" is missing from Customers; "Bob" never bought anything.
    let sheets = [
        read_one(file(
            &dir,
            "Sales.csv",
            b"Day,Who\n1,Anna\n2,Zoe\n3,Anna \n",
        )),
        read_one(file(
            &dir,
            "Customers.csv",
            b"Name,City\nBob,Berlin\nAnna,Munich\n",
        )),
    ];
    let previews = preview(&sheets);
    assert_eq!(previews[0].columns[1].link, Some(1));
    assert!(previews[1].columns.iter().all(|c| c.link.is_none()));

    let import = |name: &str, choices: &[_]| {
        let mut store = Store::create(dir.path().join(name), "Shop").unwrap();
        let (project, records) = build(&sheets, choices, &store.project().unwrap()).unwrap();
        store
            .apply_with_records(&project, ApplyOptions::default(), &records)
            .unwrap();
        assert!(store.verify().unwrap().is_empty());
        store
    };
    let names = |store: &Store| {
        let tables = store.tables().unwrap();
        let who = &tables[0].columns[1].id;
        let sales = store.records(&tables[0].id, "", 10, 0).unwrap().records;
        let names: Vec<String> = sales.iter().map(|r| r.labels[who].clone()).collect();
        let lists: Vec<(String, i64)> = tables
            .iter()
            .map(|t| {
                (
                    t.label.clone(),
                    store.records(&t.id, "", 1, 0).unwrap().total,
                )
            })
            .collect();
        (names, lists)
    };

    let both: Vec<_> = previews.iter().map(|p| Some(p.choices())).collect();
    let (found, lists) = names(&import("both.tybx", &both));
    assert_eq!(found, ["Anna", "Zoe", "Anna"]);
    assert_eq!(lists, [("Sales".into(), 3), ("Customers".into(), 3)]);

    // Without the sheet it would link to, the column gets a list of its own.
    let (found, lists) = names(&import("one.tybx", &[both[0].clone(), None]));
    assert_eq!(found, ["Anna", "Zoe", "Anna"]);
    assert_eq!(lists, [("Sales".into(), 3), ("Who".into(), 2)]);

    // So it does if the other sheet's names become links themselves.
    let mut odd = both.clone();
    odd[1].as_mut().unwrap().columns[0].own_list = true;
    let (found, lists) = names(&import("odd.tybx", &odd));
    assert_eq!(found, ["Anna", "Zoe", "Anna"]);
    assert_eq!(lists.len(), 4);
}
