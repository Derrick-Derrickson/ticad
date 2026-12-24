//! Tests for database-backed component records (T5.015, REQ_LIB_092).
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_core::jobs::Jobs;
use ticad_lib::LibId;
use ticad_lib::database::{
    ComponentSource, DatabaseError, LibraryConfig, RecordFilter, RecordKey, RecordProblem,
    SessionCache, SqlSource,
};

/// A temporary directory removed when dropped.
struct TmpDir(PathBuf);

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp_dir(tag: &str) -> TmpDir {
    let d = std::env::temp_dir().join(format!("ticad-lib-database-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    TmpDir(d)
}

const FIXTURE: &str = r#"
CREATE TABLE resistors (
    id INTEGER PRIMARY KEY, mpn TEXT, ohms INTEGER, tolerance TEXT,
    footprint TEXT, model TEXT
);
INSERT INTO resistors VALUES
    (1, 'R-10K', 10000, '1%', 'Resistor_SMD:R_0603_1608Metric', 'models/R_0603.step'),
    (2, 'R-4K7', 4700, NULL, NULL, NULL),
    (3, 'R-BARE', 100, '5%', 'R_0603_1608Metric', '');
CREATE TABLE capacitor_rows (code TEXT, maker_no TEXT, fp_lib TEXT, fp_name TEXT, farads TEXT);
INSERT INTO capacitor_rows VALUES ('C1', 'C-100N', 'Capacitor_SMD', 'C_0402_1005Metric', '100n');
CREATE VIEW capacitors AS SELECT * FROM capacitor_rows;
"#;

const CONFIG: &str = r#"
version = 1
name = "Parts"

[source]
kind = "sqlite"
path = "parts.sqlite"

[[table]]
name = "Resistors"
source = "resistors"
key = "id"
part_number = "mpn"
footprint = "footprint"
model = "model"

[table.parameters]
Resistance = "ohms"
Tolerance = "tolerance"

[[table]]
name = "Capacitors"
source = "capacitors"
key = "code"
part_number = "maker_no"
footprint_library = "fp_lib"
footprint_name = "fp_name"

[table.parameters]
Capacitance = "farads"
"#;

/// Write the fixture database and `config` into a fresh directory; returns the config path.
fn fixture(tag: &str, config: &str) -> (TmpDir, PathBuf) {
    let dir = tmp_dir(tag);
    let db = Connection::open(dir.0.join("parts.sqlite")).unwrap();
    db.execute_batch(FIXTURE).unwrap();
    db.close().unwrap();
    let path = dir.0.join("parts.toml");
    std::fs::write(&path, config).unwrap();
    (dir, path)
}

fn open(config: &Path) -> Result<SqlSource, DatabaseError> {
    SqlSource::open(&LibraryConfig::load(config)?)
}

fn params(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

fn part_numbers(records: &[ticad_lib::database::ComponentRecord]) -> Vec<&str> {
    records.iter().map(|r| r.part_number.as_str()).collect()
}

// req: REQ_LIB_092
#[test]
fn req_lib_092_sql_connector_reads_part_number_parameters_footprint_and_model_links() {
    let (_dir, config) = fixture("read", CONFIG);
    let source = open(&config).unwrap();
    assert_eq!(source.tables().unwrap(), ["Resistors", "Capacitors"]);

    let records = source.records("Resistors", &RecordFilter::default()).unwrap();
    assert_eq!(part_numbers(&records), ["R-10K", "R-4K7", "R-BARE"]);
    let first = &records[0];
    assert_eq!(first.key, RecordKey::new("Resistors", "1"));
    assert_eq!(first.parameters, params(&[("Resistance", "10000"), ("Tolerance", "1%")]));
    assert_eq!(first.footprint, Some(LibId::new("Resistor_SMD", "R_0603_1608Metric")));
    assert_eq!(first.model.as_deref(), Some("models/R_0603.step"));
    assert!(first.problems.is_empty());

    // A missing or unusable footprint link is reported on the record; the rest still load.
    assert_eq!(records[1].footprint, None);
    assert_eq!(records[1].model, None);
    assert_eq!(records[1].parameters, params(&[("Resistance", "4700")]));
    assert_eq!(records[1].problems, [RecordProblem::MissingFootprint]);
    assert_eq!(records[2].footprint, None);
    assert_eq!(records[2].model, None);
    assert_eq!(records[2].problems, [RecordProblem::BadFootprint("R_0603_1608Metric".into())]);

    let one = source.record(&RecordKey::new("Capacitors", "C1")).unwrap().unwrap();
    assert_eq!(one.part_number, "C-100N");
    assert_eq!(one.footprint, Some(LibId::new("Capacitor_SMD", "C_0402_1005Metric")));
    assert_eq!(source.record(&RecordKey::new("Capacitors", "C9")).unwrap(), None);
    assert!(matches!(
        source.records("Diodes", &RecordFilter::default()),
        Err(DatabaseError::UnknownTable(t)) if t == "Diodes"
    ));
}

#[test]
fn database_records_are_filtered_by_text_parameter_and_limit() {
    let (_dir, config) = fixture("filter", CONFIG);
    let source = open(&config).unwrap();
    let find = |filter: RecordFilter| source.records("Resistors", &filter).unwrap();

    let text = RecordFilter { text: Some("4k7".into()), ..Default::default() };
    assert_eq!(part_numbers(&find(text)), ["R-4K7"]);
    let by_value = RecordFilter { text: Some("5%".into()), ..Default::default() };
    assert_eq!(part_numbers(&find(by_value)), ["R-BARE"]);
    let equals = RecordFilter { equals: params(&[("Resistance", "10000")]), ..Default::default() };
    assert_eq!(part_numbers(&find(equals)), ["R-10K"]);
    let limit = RecordFilter { limit: Some(2), ..Default::default() };
    assert_eq!(part_numbers(&find(limit)), ["R-10K", "R-4K7"]);

    let both = RecordFilter {
        text: Some("r-".into()),
        equals: params(&[("Tolerance", "5%")]),
        limit: Some(usize::MAX),
    };
    assert_eq!(part_numbers(&find(both)), ["R-BARE"]);
    let empty = RecordFilter { text: Some(String::new()), ..Default::default() };
    assert_eq!(find(empty).len(), 3);

    let unknown = RecordFilter { equals: params(&[("Power", "1")]), ..Default::default() };
    assert!(matches!(
        source.records("Resistors", &unknown),
        Err(DatabaseError::UnknownParameter { parameter, .. }) if parameter == "Power"
    ));
}

#[test]
fn database_generated_columns_map_and_matches_are_exact() {
    let config = CONFIG.replace("Tolerance = \"tolerance\"", "Label = \"label\"");
    let (dir, path) = fixture("generated", &config);
    let db = Connection::open(dir.0.join("parts.sqlite")).unwrap();
    db.execute_batch(
        "ALTER TABLE resistors ADD COLUMN label TEXT COLLATE NOCASE
             GENERATED ALWAYS AS ('R' || ohms) VIRTUAL;",
    )
    .unwrap();
    db.close().unwrap();
    let source = open(&path).unwrap();

    let equals = |value: &str| {
        let filter = RecordFilter { equals: params(&[("Label", value)]), ..Default::default() };
        source.records("Resistors", &filter).unwrap()
    };
    assert_eq!(part_numbers(&equals("R4700")), ["R-4K7"]);
    assert!(equals("r4700").is_empty(), "the column's NOCASE collation is not used");
}

#[test]
fn database_rows_that_share_a_key_have_a_fixed_order() {
    let (dir, path) = fixture("order", CONFIG);
    let db = Connection::open(dir.0.join("parts.sqlite")).unwrap();
    db.execute_batch(
        "INSERT INTO capacitor_rows VALUES ('C1', 'C-B', NULL, NULL, '2n');
         INSERT INTO capacitor_rows VALUES ('C1', 'C-A', NULL, NULL, '2n');
         INSERT INTO capacitor_rows VALUES ('C1', 'C-A', NULL, NULL, '1n');",
    )
    .unwrap();
    db.close().unwrap();
    let source = open(&path).unwrap();
    let records = source.records("Capacitors", &RecordFilter::default()).unwrap();
    let rows: Vec<_> =
        records.iter().map(|r| (r.part_number.as_str(), r.parameters[0].1.as_str())).collect();
    assert_eq!(rows, [("C-100N", "100n"), ("C-A", "1n"), ("C-A", "2n"), ("C-B", "2n")]);
}

#[test]
fn database_library_config_maps_columns() {
    let (dir, path) = fixture("config", CONFIG);
    let config = LibraryConfig::load(&path).unwrap();
    assert_eq!(config.name, "Parts");
    // A relative database path is relative to the configuration file.
    assert_eq!(config.database_path(), dir.0.join("parts.sqlite"));
    let r = &config.tables[0];
    assert_eq!((r.name.as_str(), r.source.as_str()), ("Resistors", "resistors"));
    assert_eq!((r.key.as_str(), r.part_number.as_str()), ("id", "mpn"));
    assert_eq!(r.footprint.as_deref(), Some("footprint"));
    assert_eq!(r.model.as_deref(), Some("model"));
    assert_eq!(r.parameters["Resistance"], "ohms");
    let c = &config.tables[1];
    assert_eq!(c.footprint_library.as_deref(), Some("fp_lib"));
    assert_eq!(c.footprint_name.as_deref(), Some("fp_name"));
    assert_eq!(c.model, None);

    for (bad, names) in [
        (CONFIG.replace("version = 1", "version = 2"), "version 2"),
        (CONFIG.replace("part_number = \"mpn\"", "part_numbr = \"mpn\""), "part_numbr"),
        (CONFIG.replace("name = \"Capacitors\"", "name = \"Resistors\""), "Resistors"),
        (CONFIG.replace("footprint_name = \"fp_name\"", ""), "footprint_name"),
        (CONFIG.replace("footprint = \"footprint\"", "footprint = \"footprint\"\nfootprint_name = \"mpn\""), "footprint"),
        (CONFIG.replace("\"parts.sqlite\"", "\"file:parts.sqlite\""), "file:parts.sqlite"),
    ] {
        std::fs::write(&path, bad).unwrap();
        let message = LibraryConfig::load(&path).unwrap_err().to_string();
        assert!(message.contains(names), "{message}");
    }
}

#[test]
fn database_bad_mapping_reports_column_by_name() {
    let config = CONFIG.replace("part_number = \"mpn\"", "part_number = \"mpn_code\"");
    let (_dir, path) = fixture("mapping", &config);
    let error = open(&path).unwrap_err();
    assert!(matches!(
        &error,
        DatabaseError::MissingColumn { table, field, column, .. }
            if table == "Resistors" && field == "part_number" && column == "mpn_code"
    ));
    let message = error.to_string();
    assert!(message.contains("mpn_code") && message.contains("resistors"), "{message}");

    let (_dir2, path) = fixture("mapping-param", &CONFIG.replace("\"farads\"", "\"henries\""));
    let message = open(&path).unwrap_err().to_string();
    assert!(message.contains("henries") && message.contains("Capacitance"), "{message}");

    let (_dir3, path) = fixture("mapping-table", &CONFIG.replace("\"capacitors\"", "\"inductors\""));
    let message = open(&path).unwrap_err().to_string();
    assert!(message.contains("inductors"), "{message}");
}

#[test]
fn database_opened_read_only() {
    let (dir, path) = fixture("readonly", CONFIG);
    let db = dir.0.join("parts.sqlite");
    let before = std::fs::read(&db).unwrap();
    let source = open(&path).unwrap();
    assert!(source.is_read_only().unwrap());

    // Values that look like SQL are bound as values, not run.
    let attack = "'; DROP TABLE resistors; --";
    let filter = RecordFilter {
        text: Some(attack.into()),
        equals: params(&[("Tolerance", attack)]),
        limit: None,
    };
    assert!(source.records("Resistors", &filter).unwrap().is_empty());
    assert_eq!(source.record(&RecordKey::new("Resistors", attack)).unwrap(), None);
    assert_eq!(source.records("Resistors", &RecordFilter::default()).unwrap().len(), 3);
    assert_eq!(std::fs::read(&db).unwrap(), before);
    let mut files: Vec<_> = std::fs::read_dir(&dir.0).unwrap().map(|e| e.unwrap().file_name()).collect();
    files.sort();
    assert_eq!(files, ["parts.sqlite", "parts.toml"]);

    // A missing database is an error, never a new empty file.
    std::fs::remove_file(&db).unwrap();
    assert!(matches!(open(&path), Err(DatabaseError::Open { .. })));
    assert!(!db.exists());
}

#[test]
fn database_queries_run_as_jobs_and_are_cached_until_refresh() {
    let (dir, path) = fixture("cache", CONFIG);
    let cache = SessionCache::new(Arc::new(open(&path).unwrap()));
    let jobs = Jobs::new(2);
    let all = RecordFilter::default();
    let read = |cache: &SessionCache| {
        cache.spawn_records(&jobs, "Resistors", all.clone()).recv().unwrap().unwrap().unwrap()
    };
    assert_eq!(read(&cache).len(), 3);
    let key = RecordKey::new("Resistors", "1");
    assert!(cache.spawn_record(&jobs, key.clone()).recv().unwrap().unwrap().unwrap().is_some());

    let db = Connection::open(dir.0.join("parts.sqlite")).unwrap();
    db.execute("DELETE FROM resistors WHERE id = 1", []).unwrap();
    db.close().unwrap();

    assert_eq!(read(&cache).len(), 3, "cached");
    assert!(cache.record(&key).unwrap().is_some(), "cached");
    cache.refresh();
    assert_eq!(read(&cache).len(), 2);
    assert!(cache.record(&key).unwrap().is_none());
}
