//! Electrical spacing calculators (T3.051, REQ_RUL_212, REQ_RUL_213).

use std::path::PathBuf;

use ticad_signal::calc::spacing::{
    Iec60664, InsulationInput, Ipc2221Spacing, MaterialGroup, OvervoltageCategory,
    PollutionDegree, SpacingCase,
};
use ticad_signal::calc::Volts;

/// Nanometres of a length in millimetres.
fn nm(mm: f64) -> i64 {
    (mm * 1e6).round() as i64
}

/// The spacings of all seven cases at `volts`, in the order of the columns B1 to A7.
fn row(data: &Ipc2221Spacing, volts: f64) -> Vec<i64> {
    SpacingCase::ALL.iter().map(|&c| data.spacing(Volts(volts), c).unwrap().distance).collect()
}

fn mm_row(mm: [f64; 7]) -> Vec<i64> {
    mm.into_iter().map(nm).collect()
}

fn input(working: f64, pollution: PollutionDegree, group: MaterialGroup, category: OvervoltageCategory) -> InsulationInput {
    InsulationInput { working: Volts(working), mains: Volts(working), pollution, group, category, printed: false }
}

/// A temporary file, removed on drop.
struct TempFile(PathBuf);

impl TempFile {
    fn new(name: &str, text: &str) -> TempFile {
        let path = std::env::temp_dir().join(format!("ticad-spacing-{}-{name}", std::process::id()));
        std::fs::write(&path, text).unwrap();
        TempFile(path)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        std::fs::remove_file(&self.0).ok();
    }
}

// req: REQ_RUL_212
#[test]
fn req_rul_212_internal_external_coated_uncoated_cases() {
    let data = Ipc2221Spacing::builtin();
    assert_eq!(SpacingCase::ALL.map(SpacingCase::column), ["B1", "B2", "B3", "B4", "A5", "A6", "A7"]);
    // IPC-2221 table 6-1, row by row, at the upper voltage of each row.
    for (volts, mm) in [
        (15.0, [0.05, 0.1, 0.1, 0.05, 0.13, 0.13, 0.13]),
        (30.0, [0.05, 0.1, 0.1, 0.05, 0.13, 0.25, 0.13]),
        (50.0, [0.1, 0.6, 0.6, 0.13, 0.13, 0.4, 0.13]),
        (100.0, [0.1, 0.6, 1.5, 0.13, 0.13, 0.5, 0.13]),
        (150.0, [0.2, 0.6, 3.2, 0.4, 0.4, 0.8, 0.4]),
        (170.0, [0.2, 1.25, 3.2, 0.4, 0.4, 0.8, 0.4]),
        (250.0, [0.2, 1.25, 6.4, 0.4, 0.4, 0.8, 0.4]),
        (300.0, [0.2, 1.25, 12.5, 0.4, 0.4, 0.8, 0.8]),
        (500.0, [0.25, 2.5, 12.5, 0.8, 0.8, 1.5, 0.8]),
    ] {
        assert_eq!(row(&data, volts), mm_row(mm), "{volts} V");
        assert!(!data.spacing(Volts(volts), SpacingCase::Internal).unwrap().per_volt);
    }
    // between two rows the higher one holds
    assert_eq!(row(&data, 15.5), row(&data, 30.0));
    assert_eq!(row(&data, 1.0), row(&data, 15.0));

    for bad in [0.0, -5.0, f64::NAN, f64::INFINITY, 1e30] {
        assert!(data.spacing(Volts(bad), SpacingCase::Internal).is_err(), "{bad}");
    }
}

// req: REQ_RUL_212
#[test]
fn req_rul_212_per_volt_rule_above_table() {
    let data = Ipc2221Spacing::builtin();
    // 600 V: the 500 V spacing and 100 V times the per-volt figure of the column.
    assert_eq!(row(&data, 600.0), mm_row([0.5, 3.0, 15.0, 1.105, 1.105, 1.805, 1.105]));
    assert_eq!(row(&data, 1000.0), mm_row([1.5, 5.0, 25.0, 2.325, 2.325, 3.025, 2.325]));
    let above = data.spacing(Volts(501.0), SpacingCase::ExternalUncoated).unwrap();
    assert!(above.per_volt);
    assert_eq!(above.distance, nm(2.505));
}

// req: REQ_RUL_212
#[test]
fn req_rul_212_user_table_replaces_the_built_in_one() {
    let text = include_str!("../data/ipc2221_spacing.toml");
    assert!(text.contains("[100, 0.1, 0.6,"));
    let file = TempFile::new("mine.toml", &text.replace("[100, 0.1, 0.6,", "[100, 0.1, 0.9,"));
    let mine = Ipc2221Spacing::load(&file.0).unwrap();
    assert_eq!(mine.spacing(Volts(100.0), SpacingCase::ExternalUncoated).unwrap().distance, nm(0.9));

    // a missing or malformed table is reported with its file name
    let err = Ipc2221Spacing::load(&file.0.with_file_name("no-such-table.toml")).unwrap_err();
    assert!(err.0.contains("no-such-table.toml"), "{}", err.0);
    for (broken, needle) in [
        ("rows = [", "mine.toml"),
        ("", "rows"),
        ("rows = []\nper_volt = [0, 0, 0, 0, 0, 0, 0]", "rows"),
        ("rows = [[15, 0.1]]\nper_volt = [0, 0, 0, 0, 0, 0, 0]", "row 1"),
        ("rows = [[15, 1, 1, 1, 1, 1, 1, 1], [15, 1, 1, 1, 1, 1, 1, 1]]\nper_volt = [0, 0, 0, 0, 0, 0, 0]", "row 2"),
        ("rows = [[15, 1, 1, -1, 1, 1, 1, 1]]\nper_volt = [0, 0, 0, 0, 0, 0, 0]", "row 1"),
        ("rows = [[15, 1, 1, 1, 1, 1, 1, 1]]", "per_volt"),
    ] {
        let err = Ipc2221Spacing::parse(broken, "mine.toml").unwrap_err();
        assert!(err.0.contains("mine.toml") && err.0.contains(needle), "{broken}: {}", err.0);
    }
}

// req: REQ_RUL_213
#[test]
fn req_rul_213_creepage_by_pollution_degree_and_material_group() {
    use MaterialGroup::{I, II, IIIa, IIIb};
    use PollutionDegree::{One, Three, Two};
    let data = Iec60664::builtin();
    let creepage = |volts, pd, group| {
        data.insulation(&input(volts, pd, group, OvervoltageCategory::I)).unwrap().creepage
    };
    // IEC 60664-1 table F.4 at 250 V.
    for group in [I, II, IIIa, IIIb] {
        assert_eq!(creepage(250.0, One, group), nm(0.56));
    }
    for (group, two, three) in [(I, 1.25, 3.2), (II, 1.8, 3.6), (IIIa, 2.5, 4.0), (IIIb, 2.5, 4.0)] {
        assert_eq!(creepage(250.0, Two, group), nm(two), "{group:?}");
        assert_eq!(creepage(250.0, Three, group), nm(three), "{group:?}");
    }
    // between two rows the higher one holds: 230 V is read at 250 V
    assert_eq!(creepage(230.0, Two, IIIa), creepage(250.0, Two, IIIa));
    assert_eq!(creepage(1000.0, Three, IIIa), nm(16.0));

    // printed wiring material has its own columns, IIIb excepted at pollution degree 2
    let printed = |pd, group| {
        let mut i = input(250.0, pd, group, OvervoltageCategory::I);
        i.printed = true;
        data.insulation(&i).unwrap().creepage
    };
    assert_eq!(printed(Two, I), nm(1.0));
    assert_eq!(printed(Two, IIIa), nm(1.0));
    assert_eq!(printed(Two, IIIb), nm(2.5));
    assert_eq!(printed(Three, IIIa), nm(4.0));

    // a creepage distance is never below the clearance, and the answer says so
    let raised = data.insulation(&input(250.0, One, I, OvervoltageCategory::II)).unwrap();
    assert_eq!((raised.clearance, raised.creepage), (nm(1.5), nm(1.5)));
    assert!(raised.notes.iter().any(|n| n.contains("clearance")), "{:?}", raised.notes);

    for bad in [0.0, -1.0, f64::NAN, 1001.0] {
        let mut i = input(250.0, Two, I, OvervoltageCategory::I);
        i.working = Volts(bad);
        assert!(data.insulation(&i).is_err(), "{bad}");
    }
}

// req: REQ_RUL_213
#[test]
fn req_rul_213_clearance_by_overvoltage_category() {
    use OvervoltageCategory::{I, II, III, IV};
    let data = Iec60664::builtin();
    let at = |mains: f64, pd, category| {
        let mut i = input(mains, pd, MaterialGroup::IIIa, category);
        i.mains = Volts(mains);
        data.insulation(&i).unwrap()
    };
    // Table F.1 gives the rated impulse voltage, table F.2 (case A) the clearance.
    for (category, impulse, two, three) in [
        (I, 1500.0, 0.5, 0.8),
        (II, 2500.0, 1.5, 1.5),
        (III, 4000.0, 3.0, 3.0),
        (IV, 6000.0, 5.5, 5.5),
    ] {
        let a = at(230.0, PollutionDegree::Two, category);
        assert_eq!((a.impulse.0, a.clearance), (impulse, nm(two)), "{category:?}");
        assert_eq!(at(230.0, PollutionDegree::Three, category).clearance, nm(three), "{category:?}");
    }
    assert_eq!(at(120.0, PollutionDegree::Two, II).clearance, nm(0.5));
    assert_eq!(at(1000.0, PollutionDegree::One, IV).clearance, nm(14.0));

    // the mains voltage sets the impulse voltage, the working voltage the creepage
    let mut i = input(400.0, PollutionDegree::Two, MaterialGroup::IIIa, II);
    i.mains = Volts(230.0);
    let r = data.insulation(&i).unwrap();
    assert_eq!((r.impulse.0, r.clearance, r.creepage), (2500.0, nm(1.5), nm(4.0)));
    i.mains = Volts(1200.0);
    let err = data.insulation(&i).unwrap_err();
    assert!(err.0.contains("mains") && err.0.contains("iec60664.toml"), "{}", err.0);
}

// req: REQ_RUL_213
#[test]
fn req_rul_213_user_table_replaces_the_built_in_one() {
    let text = include_str!("../data/iec60664.toml");
    assert!(text.contains("[2500, 1.5, 1.5, 1.5]"));
    let file = TempFile::new("iec.toml", &text.replace("[2500, 1.5, 1.5, 1.5]", "[2500, 1.7, 1.7, 1.7]"));
    let mine = Iec60664::load(&file.0).unwrap();
    let r = mine
        .insulation(&input(230.0, PollutionDegree::Two, MaterialGroup::I, OvervoltageCategory::II))
        .unwrap();
    assert_eq!(r.clearance, nm(1.7));

    let err = Iec60664::load(&file.0.with_file_name("no-such-table.toml")).unwrap_err();
    assert!(err.0.contains("no-such-table.toml"), "{}", err.0);
    let err = Iec60664::parse("[impulse", "mine.toml").unwrap_err();
    assert!(err.0.contains("mine.toml"), "{}", err.0);
    for section in ["impulse", "clearance", "creepage"] {
        let broken = text.replace(&format!("[{section}]"), "[other]");
        let err = Iec60664::parse(&broken, "mine.toml").unwrap_err();
        assert!(err.0.contains("mine.toml") && err.0.contains(section), "{section}: {}", err.0);
    }
}
