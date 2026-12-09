use tempfile::TempDir;
use tinyybox_core::{
    ApplyOptions, ColumnDef, ColumnType, Error, Literal, Op, Project, Store, TableDef,
};

fn base() -> Project {
    Project::new("Corner Shop").table(
        TableDef::new("tbl_products", "products", "Products")
            .column(ColumnDef::new("col_name", "name", "Name", ColumnType::Text).required())
            .column(ColumnDef::new(
                "col_price",
                "price_cents",
                "Price",
                ColumnType::Integer,
            )),
    )
}

fn open(dir: &TempDir) -> Store {
    Store::open(dir.path().join("shop.tybx")).unwrap()
}

fn create(dir: &TempDir) -> Store {
    Store::create(dir.path().join("shop.tybx"), "Corner Shop").unwrap()
}

fn apply(store: &mut Store, project: &Project) -> tinyybox_core::Applied {
    store
        .apply(
            project,
            ApplyOptions {
                backup: false,
                ..Default::default()
            },
        )
        .unwrap()
}

fn apply_destructive(store: &mut Store, project: &Project) {
    store
        .apply(
            project,
            ApplyOptions {
                backup: false,
                allow_destructive: true,
            },
        )
        .unwrap();
}

fn insert(store: &Store, name: &str, price: Option<i64>) {
    store
        .connection()
        .execute(
            r#"INSERT INTO "t_products" ("name", "price_cents") VALUES (?1, ?2)"#,
            rusqlite::params![name, price],
        )
        .unwrap();
}

fn price_value(store: &Store) -> Option<f64> {
    store
        .connection()
        .query_row(
            r#"SELECT "price_cents" FROM "t_products" ORDER BY "id" LIMIT 1"#,
            [],
            |row| row.get(0),
        )
        .unwrap()
}

#[test]
fn creates_and_reopens_a_file() {
    let dir = TempDir::new().unwrap();
    let store = create(&dir);
    let meta = store.meta().unwrap();
    assert_eq!(meta.name, "Corner Shop");
    assert_eq!(meta.format_version, tinyybox_core::FORMAT_VERSION);
    assert_eq!(meta.table_count, 0);
    drop(store);

    let store = open(&dir);
    assert_eq!(store.project().unwrap().name, "Corner Shop");
    assert!(store.verify().unwrap().is_empty());
}

#[test]
fn refuses_a_sqlite_file_it_did_not_create() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("other.db");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE something (a TEXT)")
            .unwrap();
    }
    assert!(matches!(Store::open(&path), Err(Error::NotTinyybox { .. })));
}

#[test]
fn refuses_a_newer_format() {
    let dir = TempDir::new().unwrap();
    let store = create(&dir);
    store
        .connection()
        .execute_batch("PRAGMA user_version = 99")
        .unwrap();
    drop(store);
    assert!(matches!(
        Store::open(dir.path().join("shop.tybx")),
        Err(Error::UnsupportedFormat { .. })
    ));
}

#[test]
fn creates_a_table_and_keeps_rows() {
    let dir = TempDir::new().unwrap();
    let mut store = create(&dir);
    let applied = apply(&mut store, &base());
    assert!(applied
        .plan
        .ops
        .iter()
        .any(|op| matches!(op, Op::CreateTable { .. })));

    insert(&store, "Soap", Some(250));
    let rows = store.rows("products", 10).unwrap();
    assert_eq!(
        rows.columns,
        vec!["id".to_string(), "name".into(), "price_cents".into()]
    );
    assert_eq!(rows.rows.len(), 1);
    assert_eq!(rows.rows[0][1], Some("Soap".into()));
    assert!(store.verify().unwrap().is_empty());
}

#[test]
fn adding_a_column_preserves_rows() {
    let dir = TempDir::new().unwrap();
    let mut store = create(&dir);
    apply(&mut store, &base());
    insert(&store, "Soap", Some(250));

    let mut project = base();
    project.tables[0].columns.push(ColumnDef::new(
        "col_stock",
        "stock",
        "Stock",
        ColumnType::Integer,
    ));
    let applied = apply(&mut store, &project);
    assert_eq!(applied.plan.ops.len(), 1);
    assert!(matches!(&applied.plan.ops[0], Op::AddColumn { .. }));

    let rows = store.rows("products", 10).unwrap();
    assert_eq!(rows.rows[0][1], Some("Soap".into()));
    assert_eq!(rows.rows[0][3], None);
    assert!(store.verify().unwrap().is_empty());
}

#[test]
fn a_required_column_with_a_default_backfills_rows() {
    let dir = TempDir::new().unwrap();
    let mut store = create(&dir);
    apply(&mut store, &base());
    insert(&store, "Soap", Some(250));

    let mut project = base();
    project.tables[0].columns.push(
        ColumnDef::new("col_stock", "stock", "Stock", ColumnType::Integer)
            .required()
            .default(Literal::Int(0)),
    );
    apply(&mut store, &project);

    let rows = store.rows("products", 10).unwrap();
    assert_eq!(rows.rows[0][3], Some("0".into()));
}

#[test]
fn a_required_column_without_a_default_is_rejected_when_rows_exist() {
    let dir = TempDir::new().unwrap();
    let mut store = create(&dir);
    apply(&mut store, &base());
    insert(&store, "Soap", Some(250));

    let mut project = base();
    project.tables[0]
        .columns
        .push(ColumnDef::new("col_stock", "stock", "Stock", ColumnType::Integer).required());
    let result = store.apply(
        &project,
        ApplyOptions {
            backup: false,
            allow_destructive: true,
        },
    );
    assert!(matches!(result, Err(Error::Invalid(_))));
    // Nothing changed.
    assert!(store.verify().unwrap().is_empty());
    assert_eq!(store.tables().unwrap(), base().tables);
}

#[test]
fn a_required_column_can_be_added_to_an_empty_table() {
    let dir = TempDir::new().unwrap();
    let mut store = create(&dir);
    apply(&mut store, &base());

    let mut project = base();
    project.tables[0]
        .columns
        .push(ColumnDef::new("col_stock", "stock", "Stock", ColumnType::Integer).required());
    apply(&mut store, &project);
    assert!(store.verify().unwrap().is_empty());
    assert_eq!(store.tables().unwrap()[0].columns.len(), 3);
}

#[test]
fn renaming_a_column_keeps_data() {
    let dir = TempDir::new().unwrap();
    let mut store = create(&dir);
    apply(&mut store, &base());
    insert(&store, "Soap", Some(250));

    let mut project = base();
    project.tables[0].columns[0].name = "title".into();
    project.tables[0].columns[0].label = "Title".into();
    let applied = apply(&mut store, &project);
    assert!(matches!(&applied.plan.ops[0], Op::RenameColumn { .. }));

    let rows = store.rows("products", 10).unwrap();
    assert_eq!(rows.columns[1], "title");
    assert_eq!(rows.rows[0][1], Some("Soap".into()));
    assert!(store.verify().unwrap().is_empty());
}

#[test]
fn changing_a_type_is_destructive_but_keeps_values() {
    let dir = TempDir::new().unwrap();
    let mut store = create(&dir);
    apply(&mut store, &base());
    insert(&store, "Soap", Some(250));

    let mut project = base();
    project.tables[0].columns[1].ty = ColumnType::Real;

    let refused = store.apply(
        &project,
        ApplyOptions {
            backup: false,
            allow_destructive: false,
        },
    );
    assert!(matches!(refused, Err(Error::Destructive(_))));

    apply_destructive(&mut store, &project);
    // REAL affinity turns 250 into 250.0, which is exactly why a type
    // change counts as destructive.
    assert_eq!(price_value(&store), Some(250.0));
    assert!(store.verify().unwrap().is_empty());
}

#[test]
fn dropping_a_column_loses_only_that_column() {
    let dir = TempDir::new().unwrap();
    let mut store = create(&dir);
    apply(&mut store, &base());
    insert(&store, "Soap", Some(250));

    let mut project = base();
    project.tables[0].columns.remove(1);
    apply_destructive(&mut store, &project);

    let rows = store.rows("products", 10).unwrap();
    assert_eq!(rows.columns, vec!["id".to_string(), "name".into()]);
    assert_eq!(rows.rows[0][1], Some("Soap".into()));
    assert!(store.verify().unwrap().is_empty());
}

#[test]
fn renaming_a_table_keeps_data() {
    let dir = TempDir::new().unwrap();
    let mut store = create(&dir);
    apply(&mut store, &base());
    insert(&store, "Soap", Some(250));

    let mut project = base();
    project.tables[0].name = "items".into();
    let applied = apply(&mut store, &project);
    assert!(matches!(&applied.plan.ops[0], Op::RenameTable { .. }));

    assert_eq!(store.rows("items", 10).unwrap().rows.len(), 1);
    assert!(store.verify().unwrap().is_empty());
}

#[test]
fn dropping_a_table_requires_permission() {
    let dir = TempDir::new().unwrap();
    let mut store = create(&dir);
    apply(&mut store, &base());

    let project = Project::new("Corner Shop");
    assert!(matches!(
        store.apply(
            &project,
            ApplyOptions {
                backup: false,
                allow_destructive: false
            }
        ),
        Err(Error::Destructive(_))
    ));
    assert!(store.rows("products", 1).is_ok());

    apply_destructive(&mut store, &project);
    assert!(store.rows("products", 1).is_err());
}

#[test]
fn tightening_a_column_to_required_rejects_nulls() {
    let dir = TempDir::new().unwrap();
    let mut store = create(&dir);
    apply(&mut store, &base());
    insert(&store, "Soap", None);

    let mut project = base();
    project.tables[0].columns[1].required = true;
    let result = store.apply(
        &project,
        ApplyOptions {
            backup: false,
            allow_destructive: true,
        },
    );
    assert!(matches!(result, Err(Error::Invalid(_))));
    assert!(store.verify().unwrap().is_empty());
}

#[test]
fn changing_choices_rejects_values_outside_the_new_list() {
    let dir = TempDir::new().unwrap();
    let mut store = create(&dir);
    apply(&mut store, &base());
    insert(&store, "Soap", Some(250));

    let mut project = base();
    project.tables[0].columns[1].ty = ColumnType::Choice;
    project.tables[0].columns[1].choices = vec!["100".into(), "200".into()];

    let result = store.apply(
        &project,
        ApplyOptions {
            backup: false,
            allow_destructive: true,
        },
    );
    assert!(matches!(result, Err(Error::Invalid(_))));
    assert!(store.verify().unwrap().is_empty());

    project.tables[0].columns[1].choices = vec!["100".into(), "250".into()];
    apply_destructive(&mut store, &project);
    assert!(store.verify().unwrap().is_empty());
}

#[test]
fn metadata_only_changes_are_persisted_without_ddl() {
    let dir = TempDir::new().unwrap();
    let mut store = create(&dir);
    apply(&mut store, &base());

    let mut project = base();
    project.tables[0].label = "Items for sale".into();
    project.tables[0].columns[0].label = "Product name".into();
    let applied = apply(&mut store, &project);
    assert!(applied.plan.is_empty());

    let stored = store.project().unwrap();
    assert_eq!(stored.tables[0].label, "Items for sale");
    assert_eq!(stored.tables[0].columns[0].label, "Product name");
}

#[test]
fn reordering_columns_is_metadata_only() {
    let dir = TempDir::new().unwrap();
    let mut store = create(&dir);
    apply(&mut store, &base());

    let mut project = base();
    project.tables[0].columns.swap(0, 1);
    let applied = apply(&mut store, &project);
    assert!(applied.plan.is_empty());
    assert!(store.verify().unwrap().is_empty());

    let stored = store.project().unwrap();
    assert_eq!(stored.tables[0].columns[0].name, "price_cents");
}

#[test]
fn verify_reports_tampering() {
    let dir = TempDir::new().unwrap();
    let mut store = create(&dir);
    apply(&mut store, &base());
    assert!(store.verify().unwrap().is_empty());

    store
        .connection()
        .execute_batch(r#"ALTER TABLE "t_products" ADD COLUMN "sneaky" TEXT"#)
        .unwrap();
    let issues = store.verify().unwrap();
    assert!(issues.iter().any(|issue| issue.contains("sneaky")));
}

#[test]
fn verify_reports_a_missing_table() {
    let dir = TempDir::new().unwrap();
    let mut store = create(&dir);
    apply(&mut store, &base());

    store
        .connection()
        .execute_batch(r#"DROP TABLE "t_products""#)
        .unwrap();
    let issues = store.verify().unwrap();
    assert!(issues.iter().any(|issue| issue.contains("missing")));
}

#[test]
fn a_backup_is_written_before_a_destructive_change() {
    let dir = TempDir::new().unwrap();
    let mut store = create(&dir);
    apply(&mut store, &base());
    insert(&store, "Soap", Some(250));

    let mut project = base();
    project.tables[0].columns.remove(1);
    let applied = store
        .apply(
            &project,
            ApplyOptions {
                backup: true,
                allow_destructive: true,
            },
        )
        .unwrap();

    let backup = applied.backup.expect("backup path");
    assert!(backup.exists());
    let backup_store = Store::open(&backup).unwrap();
    assert_eq!(backup_store.tables().unwrap().len(), 1);
    assert_eq!(backup_store.tables().unwrap()[0].columns.len(), 2);
    assert_eq!(
        backup_store
            .connection()
            .query_row(r#"SELECT "price_cents" FROM "t_products""#, [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap(),
        250
    );
}

#[test]
fn refuses_to_create_over_an_unmanaged_table() {
    let dir = TempDir::new().unwrap();
    let store = create(&dir);
    store
        .connection()
        .execute_batch(r#"CREATE TABLE "t_orders" ("id" INTEGER PRIMARY KEY)"#)
        .unwrap();

    let project =
        Project::new("Corner Shop").table(TableDef::new("tbl_orders", "orders", "Orders").column(
            ColumnDef::new("col_total", "total", "Total", ColumnType::Integer),
        ));
    assert!(matches!(store.plan(&project), Err(Error::Invalid(_))));
}

#[test]
fn refuses_to_swap_table_names_in_one_step() {
    let dir = TempDir::new().unwrap();
    let mut store = create(&dir);

    let two = Project::new("Corner Shop")
        .table(
            TableDef::new("tbl_a", "alpha", "Alpha").column(ColumnDef::new(
                "col_a",
                "title",
                "Title",
                ColumnType::Text,
            )),
        )
        .table(
            TableDef::new("tbl_b", "beta", "Beta").column(ColumnDef::new(
                "col_b",
                "title",
                "Title",
                ColumnType::Text,
            )),
        );
    apply(&mut store, &two);

    let mut swapped = two.clone();
    swapped.tables[0].name = "beta".into();
    swapped.tables[1].name = "alpha".into();
    assert!(matches!(store.plan(&swapped), Err(Error::Invalid(_))));
}

/// Two lists as imported from two files: sales name customers as plain text.
fn unlinked(dir: &TempDir) -> Store {
    let mut store = create(dir);
    let text = |id: &str, name: &str| ColumnDef::new(id, name, name, ColumnType::Text);
    let project = Project::new("Corner Shop")
        .table(
            TableDef::new("tbl_s", "sales", "Sales")
                .column(text("s_note", "note"))
                .column(text("s_customer", "customer")),
        )
        .table(
            TableDef::new("tbl_c", "customers", "Customers")
                .column(text("c_name", "name"))
                .column(text("c_city", "city")),
        );
    apply(&mut store, &project);
    store
        .connection()
        .execute_batch(
            "INSERT INTO t_customers (name, city) VALUES ('Anna', 'Munich'), ('Bob', 'Berlin');
             INSERT INTO t_sales (note, customer) VALUES
               ('a', 'Bob'), ('b', 'Anna'), ('c', NULL), ('d', 'Zoe'), ('e', 'Zoe');",
        )
        .unwrap();
    store
}

const LINK: ApplyOptions = ApplyOptions {
    allow_destructive: true,
    backup: false,
};

#[test]
fn links_a_column_and_adds_what_is_missing() {
    let dir = TempDir::new().unwrap();
    let mut store = unlinked(&dir);
    let plan = store.plan_link("s_customer", "c_name").unwrap();
    assert!(matches!(
        plan.ops[0],
        Op::LinkColumn {
            found: 2,
            missing: 1,
            ..
        }
    ));
    store.link("s_customer", "c_name", LINK).unwrap();

    let column = &store.project().unwrap().tables[0].columns[1];
    assert_eq!(column.id, "s_customer");
    assert_eq!(column.ty, ColumnType::Link);
    assert_eq!(store.verify().unwrap(), Vec::<String>::new());
    let page = store.records("tbl_s", "", 10, 0).unwrap();
    let names: Vec<_> = page
        .records
        .iter()
        .map(|r| (r.id, r.labels.get("s_customer").map(String::as_str)))
        .collect();
    assert_eq!(
        names,
        [
            (1, Some("Bob")),
            (2, Some("Anna")),
            (3, None),
            (4, Some("Zoe")),
            (5, Some("Zoe"))
        ]
    );
    assert_eq!(store.records("tbl_c", "", 10, 0).unwrap().total, 3);
}

#[test]
fn linking_is_gated_and_backed_up() {
    let dir = TempDir::new().unwrap();
    let mut store = unlinked(&dir);
    let refused = store.link("s_customer", "c_name", ApplyOptions::default());
    assert!(matches!(refused, Err(Error::Destructive(_))));

    let options = ApplyOptions {
        backup: true,
        ..LINK
    };
    let applied = store.link("s_customer", "c_name", options).unwrap();
    let backup = Store::open(applied.backup.unwrap()).unwrap();
    assert_eq!(backup.tables().unwrap()[0].columns[1].ty, ColumnType::Text);
    let names = backup.rows("sales", 1).unwrap().rows;
    assert!(names[0].contains(&Some("Bob".to_string())));
}

#[test]
fn refuses_links_that_make_no_sense() {
    let dir = TempDir::new().unwrap();
    let mut store = unlinked(&dir);
    let before = store.project().unwrap();
    let pairs = [
        // "Zoe" was sold to twice, so a customer cannot point at one sale.
        ("c_name", "s_customer"),
        // Nothing in common.
        ("s_note", "c_name"),
        // The same list.
        ("s_note", "s_customer"),
    ];
    store
        .connection()
        .execute("UPDATE t_customers SET name = 'Zoe' WHERE id = 1", [])
        .unwrap();
    for (column, key) in pairs {
        let refused = store.link(column, key, LINK);
        assert!(matches!(refused, Err(Error::Link(_))), "{column} {key}");
    }
    assert_eq!(store.project().unwrap(), before);
    assert_eq!(store.verify().unwrap(), Vec::<String>::new());
}
