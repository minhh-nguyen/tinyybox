use tempfile::TempDir;
use tinyybox_core::{
    ApplyOptions, ColumnDef, ColumnType, Error, Literal, NewRecord, Project, Store, TableDef,
    Values,
};

const NO_BACKUP: ApplyOptions = ApplyOptions {
    allow_destructive: false,
    backup: false,
};

fn project() -> Project {
    Project::new("Shop")
        .table(
            TableDef::new("tbl_c", "customers", "Customers")
                .column(ColumnDef::new("c_name", "name", "Name", ColumnType::Text).required()),
        )
        .table(
            TableDef::new("tbl_o", "orders", "Orders")
                .column(
                    ColumnDef::new("o_customer", "customer", "Customer", ColumnType::Link)
                        .links_to("tbl_c"),
                )
                .column(ColumnDef::new(
                    "o_total",
                    "total",
                    "Total",
                    ColumnType::Money,
                )),
        )
}

fn text(value: &str) -> Option<Literal> {
    Some(Literal::Text(value.into()))
}

fn int(value: i64) -> Option<Literal> {
    Some(Literal::Int(value))
}

fn values<const N: usize>(pairs: [(&str, Option<Literal>); N]) -> Values {
    pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

fn customer(store: &mut Store, name: &str) -> i64 {
    store
        .insert_record("tbl_c", &values([("c_name", text(name))]))
        .unwrap()
        .id
}

fn order(store: &mut Store, customer: i64, total: i64) -> i64 {
    store
        .insert_record(
            "tbl_o",
            &values([("o_customer", int(customer)), ("o_total", int(total))]),
        )
        .unwrap()
        .id
}

fn setup() -> (TempDir, Store) {
    let dir = TempDir::new().unwrap();
    let mut store = Store::create(dir.path().join("s.tybx"), "Shop").unwrap();
    store.apply(&project(), NO_BACKUP).unwrap();
    (dir, store)
}

/// Everything in both tables, for before/after comparison.
fn dump(store: &Store) -> Vec<tinyybox_core::Record> {
    let mut all = store.records("tbl_c", "", 100, 0).unwrap().records;
    all.extend(store.records("tbl_o", "", 100, 0).unwrap().records);
    all
}

#[test]
fn edits_can_be_undone_newest_first() {
    let (_dir, mut store) = setup();
    let empty = dump(&store);
    let added = store
        .insert_record("tbl_c", &values([("c_name", text("Anna"))]))
        .unwrap();
    let with_anna = dump(&store);
    let renamed = store
        .update_record("tbl_c", added.id, &values([("c_name", text("Ana"))]))
        .unwrap();
    let with_ana = dump(&store);
    let deleted = store.delete_record("tbl_c", added.id).unwrap();
    assert_eq!(dump(&store), empty);

    store.undo(&deleted.undo).unwrap();
    assert_eq!(dump(&store), with_ana);
    store.undo(&renamed.undo).unwrap();
    assert_eq!(dump(&store), with_anna);
    store.undo(&added.undo).unwrap();
    assert_eq!(dump(&store), empty);
}

#[test]
fn rejects_values_that_do_not_fit() {
    let (_dir, mut store) = setup();
    let anna = customer(&mut store, "Anna");
    let before = dump(&store);
    for bad in [
        values([("o_total", text("cheap"))]),
        values([("o_total", Some(Literal::Real(2.5)))]),
        values([("o_customer", int(999))]),
        values([("o_customer", text("Anna"))]),
    ] {
        let error = store.insert_record("tbl_o", &bad).unwrap_err();
        assert!(matches!(error, Error::Value { .. }), "{error}");
    }
    assert!(store.insert_record("tbl_c", &Values::new()).is_err());
    assert!(store
        .update_record("tbl_c", anna, &values([("c_name", None)]))
        .is_err());
    assert!(matches!(
        store.update_record("tbl_c", 999, &values([("c_name", text("X"))])),
        Err(Error::RecordNotFound { .. })
    ));
    assert_eq!(dump(&store), before);
}

#[test]
fn links_show_names_and_can_be_searched() {
    let (_dir, mut store) = setup();
    let anna = customer(&mut store, "Anna Schmidt");
    let bob = customer(&mut store, "Bob 100%");
    order(&mut store, anna, 250);
    order(&mut store, bob, 1000);

    let page = store.records("tbl_o", "schmidt", 100, 0).unwrap();
    assert_eq!(page.total, 1);
    assert_eq!(page.records[0].labels["o_customer"], "Anna Schmidt");
    assert_eq!(store.records("tbl_o", "2.50", 100, 0).unwrap().total, 1);
    assert_eq!(store.records("tbl_o", "%", 100, 0).unwrap().total, 1);

    let page = store.records("tbl_o", "", 1, 1).unwrap();
    assert_eq!((page.total, page.records.len()), (2, 1));

    let options = store.link_options("tbl_c", "an", 10).unwrap();
    assert_eq!(options.len(), 1);
    assert_eq!(options[0].id, anna);
}

#[test]
fn a_linked_record_cannot_be_deleted() {
    let (_dir, mut store) = setup();
    let anna = customer(&mut store, "Anna");
    order(&mut store, anna, 250);
    let before = dump(&store);
    assert!(matches!(
        store.delete_record("tbl_c", anna),
        Err(Error::InUse { count: 1 })
    ));
    assert_eq!(dump(&store), before);
}

#[test]
fn combining_moves_links_and_can_be_undone() {
    let (_dir, mut store) = setup();
    let anna = customer(&mut store, "Anna Schmidt");
    let short = customer(&mut store, "A. Schmidt");
    let lower = customer(&mut store, "anna schmidt");
    for id in [anna, short, short, lower] {
        order(&mut store, id, 100);
    }
    let before = dump(&store);

    let change = store
        .combine_records("tbl_c", anna, &[short, lower])
        .unwrap();
    assert_eq!(store.records("tbl_c", "", 100, 0).unwrap().total, 1);
    let orders = store.records("tbl_o", "", 100, 0).unwrap();
    assert_eq!(orders.total, 4);
    assert!(orders
        .records
        .iter()
        .all(|record| record.values["o_customer"] == int(anna)));
    assert!(store.verify().unwrap().is_empty());

    store.undo(&change.undo).unwrap();
    assert_eq!(dump(&store), before);
}

#[test]
fn a_failed_combine_changes_nothing() {
    let (_dir, mut store) = setup();
    let anna = customer(&mut store, "Anna");
    let ana = customer(&mut store, "Ana");
    order(&mut store, ana, 100);
    let before = dump(&store);
    assert!(store.combine_records("tbl_c", anna, &[]).is_err());
    assert!(store.combine_records("tbl_c", anna, &[anna]).is_err());
    assert!(store.combine_records("tbl_c", anna, &[ana, 999]).is_err());
    assert!(store.combine_records("tbl_c", 999, &[ana]).is_err());
    assert_eq!(dump(&store), before);
}

#[test]
fn self_links_survive_combine_and_undo() {
    let (_dir, mut store) = setup();
    let mut project = project();
    project.tables[0].columns.push(
        ColumnDef::new("c_ref", "referred_by", "Referred by", ColumnType::Link).links_to("tbl_c"),
    );
    store.apply(&project, NO_BACKUP).unwrap();
    let anna = customer(&mut store, "Anna");
    let a = customer(&mut store, "A");
    let b = customer(&mut store, "B");
    for (id, by) in [(a, b), (b, a), (anna, a)] {
        store
            .update_record("tbl_c", id, &values([("c_ref", int(by))]))
            .unwrap();
    }
    let before = dump(&store);
    let change = store.combine_records("tbl_c", anna, &[a, b]).unwrap();
    assert!(store.verify().unwrap().is_empty());
    store.undo(&change.undo).unwrap();
    assert_eq!(dump(&store), before);
}

#[test]
fn rebuilding_or_renaming_a_linked_table_keeps_links() {
    let (_dir, mut store) = setup();
    let anna = customer(&mut store, "Anna");
    order(&mut store, anna, 250);

    let mut project = project();
    project.tables[0].name = "clients".into();
    project.tables[0].columns[0].default = Some(Literal::Text("?".into()));
    project.tables[1].columns[0].required = true;
    store.apply(&project, NO_BACKUP).unwrap();

    assert!(store.verify().unwrap().is_empty());
    let orders = store.records("tbl_o", "", 100, 0).unwrap();
    assert_eq!(orders.records[0].labels["o_customer"], "Anna");
    // Foreign keys are enforced again after the apply.
    assert!(store
        .connection()
        .execute("INSERT INTO t_orders (customer) VALUES (999)", [])
        .is_err());
}

#[test]
fn refuses_to_reinterpret_links_and_money() {
    let (_dir, mut store) = setup();
    let anna = customer(&mut store, "Anna");
    order(&mut store, anna, 250);
    let stored = store.project().unwrap();
    let force = ApplyOptions {
        allow_destructive: true,
        backup: false,
    };

    let mut to_link = project();
    to_link.tables[0].columns[0] = ColumnDef::new("c_name", "name", "Name", ColumnType::Link)
        .required()
        .links_to("tbl_o");
    let mut retarget = project();
    retarget.tables[1].columns[0].target = Some("tbl_o".into());
    let mut to_real = project();
    to_real.tables[1].columns[1].ty = ColumnType::Real;

    for bad in [to_link, retarget, to_real] {
        assert!(matches!(store.apply(&bad, force), Err(Error::Invalid(_))));
    }
    assert_eq!(store.project().unwrap(), stored);
    assert!(store.verify().unwrap().is_empty());
}

#[test]
fn links_must_point_at_a_table_in_the_project() {
    let mut missing = project();
    missing.tables[1].columns[0].target = None;
    assert!(missing.validate().is_err());
    missing.tables[1].columns[0].target = Some("tbl_x".into());
    assert!(missing.validate().is_err());
    let mut stray = project();
    stray.tables[0].columns[0].target = Some("tbl_o".into());
    assert!(stray.validate().is_err());
}

#[test]
fn verify_reports_broken_links() {
    let (_dir, store) = setup();
    store
        .connection()
        .execute_batch(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO t_orders (customer) VALUES (999);",
        )
        .unwrap();
    assert_eq!(store.verify().unwrap().len(), 1);
    store
        .connection()
        .execute_batch(
            "DROP TABLE t_orders;
             CREATE TABLE t_orders (id INTEGER PRIMARY KEY, customer INTEGER, total INTEGER);",
        )
        .unwrap();
    assert_eq!(store.verify().unwrap().len(), 1);
}

#[test]
fn schema_and_records_are_written_together_or_not_at_all() {
    let dir = TempDir::new().unwrap();
    let mut store = Store::create(dir.path().join("s.tybx"), "Shop").unwrap();
    let record = |table: &str, id, values| NewRecord {
        table: table.into(),
        id,
        values,
    };
    let anna = record("tbl_c", 1, values([("c_name", text("Anna"))]));

    let dangling = [
        anna.clone(),
        record("tbl_o", 1, values([("o_customer", int(7))])),
    ];
    assert!(store
        .apply_with_records(&project(), NO_BACKUP, &dangling)
        .is_err());
    assert!(store.tables().unwrap().is_empty());
    assert!(store.verify().unwrap().is_empty());

    let good = [
        record("tbl_o", 1, values([("o_customer", int(1))])),
        anna.clone(),
    ];
    store
        .apply_with_records(&project(), NO_BACKUP, &good)
        .unwrap();
    assert_eq!(dump(&store).len(), 2);
    assert!(store.verify().unwrap().is_empty());

    // Only tables created by the same apply may receive rows.
    let late = [record("tbl_c", 2, values([("c_name", text("Bob"))]))];
    assert!(store
        .apply_with_records(&project(), NO_BACKUP, &late)
        .is_err());
}

#[test]
fn version_1_files_are_upgraded_on_the_next_schema_change() {
    let (dir, store) = setup();
    store
        .connection()
        .execute_batch(
            "PRAGMA user_version = 1;
             UPDATE _tybx_meta SET value = '1' WHERE key = 'format_version';",
        )
        .unwrap();
    drop(store);
    let mut store = Store::open(dir.path().join("s.tybx")).unwrap();
    assert_eq!(store.meta().unwrap().format_version, 1);
    store.apply(&project(), NO_BACKUP).unwrap();
    assert_eq!(store.meta().unwrap().format_version, 2);
    let version: i64 = store
        .connection()
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 2);
}

#[test]
fn unusual_datetime_text_is_rejected_without_panicking() {
    let (_dir, mut store) = setup();
    let mut project = project();
    project.tables[1]
        .columns
        .push(ColumnDef::new("o_at", "at", "At", ColumnType::Datetime));
    store.apply(&project, NO_BACKUP).unwrap();
    assert!(store
        .insert_record("tbl_o", &values([("o_at", text("ééééééééééé"))]))
        .is_err());
}
