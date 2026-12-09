use serde_json::{json, Value};
use tempfile::TempDir;
use tinyybox_app::Session;

fn choices() -> Value {
    json!([{ "list_name": "Sales", "columns": [
        { "label": "Customer", "own_list": true },
        { "label": "Total", "own_list": false },
    ]}])
}

#[test]
fn a_spreadsheet_becomes_an_editable_file() {
    let dir = TempDir::new().unwrap();
    let sheet = dir.path().join("sales.csv");
    let file = dir.path().join("shop.tybx");
    std::fs::write(&sheet, "Customer,Total\nAnna,2.50\nAna,3.00\nAnna,1.00\n").unwrap();

    let mut session = Session::default();
    let preview = session.call("preview", json!({ "path": sheet })).unwrap();
    assert_eq!(preview[0]["columns"][0]["own_list"], false);
    let project = session
        .call("import", json!({ "choices": choices(), "path": file }))
        .unwrap();
    let customers = project["tables"][1]["id"].clone();
    let total = |session: &mut Session| {
        session
            .call("records", json!({ "table": customers, "limit": 10 }))
            .unwrap()["total"]
            .clone()
    };

    let combine = json!({ "table": customers, "id": 1, "others": [2] });
    session.call("combine", combine).unwrap();
    assert_eq!(total(&mut session), 1);
    session.call("undo", json!({})).unwrap();
    assert_eq!(total(&mut session), 2);
    assert!(session.call("undo", json!({})).is_err());

    session.call("close", json!({})).unwrap();
    assert!(session
        .call("records", json!({ "table": customers, "limit": 1 }))
        .is_err());
    session.call("open", json!({ "path": file })).unwrap();
    assert_eq!(total(&mut session), 2);
}

#[test]
fn a_failed_import_leaves_no_file_behind_and_never_overwrites_one() {
    let dir = TempDir::new().unwrap();
    let sheet = dir.path().join("sales.csv");
    let file = dir.path().join("shop.tybx");
    std::fs::write(&sheet, "Customer,Total\nAnna,2.50\n").unwrap();
    let mut session = Session::default();
    session.call("preview", json!({ "path": sheet })).unwrap();

    let bad = json!([{ "list_name": "Sales", "columns": [] }]);
    assert!(session
        .call("import", json!({ "choices": bad, "path": file }))
        .is_err());
    assert!(!file.exists());

    std::fs::write(&file, "precious").unwrap();
    assert!(session
        .call("import", json!({ "choices": choices(), "path": file }))
        .is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "precious");
}

#[test]
fn two_imported_files_can_be_linked_from_either_end() {
    let dir = TempDir::new().unwrap();
    let mut session = Session::default();
    let mut project = Value::Null;
    for (name, text) in [
        ("sales", "Customer,Total\nBob ,1.00\nAnna,2.00\nBob,3.00\n"),
        ("customers", "Name,City\nAnna,Munich\nBob,Berlin\n"),
    ] {
        let sheet = dir.path().join(format!("{name}.csv"));
        std::fs::write(&sheet, text).unwrap();
        let choices = session.call("preview", json!({ "path": sheet })).unwrap();
        let file = dir.path().join("shop.tybx");
        project = session
            .call("import", json!({ "choices": choices, "path": file }))
            .unwrap();
    }
    let customer = &project["tables"][0]["columns"][0]["id"];
    let name = &project["tables"][1]["columns"][0]["id"];

    let backwards = json!({ "column": name, "key": customer });
    let plan = session.call("plan_link", backwards).unwrap();
    assert_eq!(
        plan,
        json!({ "column": customer, "key": name, "found": 2, "missing": 0 })
    );
    let project = session.call("link", plan).unwrap();
    assert_eq!(project["tables"][0]["columns"][0]["type"], "link");
}
