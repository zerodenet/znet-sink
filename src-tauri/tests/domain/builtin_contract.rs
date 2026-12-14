use gui_lib::services::{app_database::AppDatabase, builtin_rules};

#[test]
fn frontend_builtin_fixture_matches_host_serialization() {
    let dir = tempfile::tempdir().unwrap();
    let db = AppDatabase::open_in(dir.path()).unwrap();
    let catalog = builtin_rules::install_embedded_catalog(&db, &Default::default()).unwrap();
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/builtin-rule-sets.json"
    ))
    .unwrap();
    assert_eq!(serde_json::to_value(catalog).unwrap(), fixture);
}
