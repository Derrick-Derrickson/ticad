//! Electrical spacing from voltage (REQ_RUL_212, REQ_RUL_213, ARCH_SIG_004).
//!
//! * IPC-2221 table 6-1: the minimum spacing for a voltage and a conductor case, with the
//!   per-volt rule above the last row.
//! * IEC 60664-1: the clearance from the rated impulse voltage (tables F.1 and F.2, case A) and
//!   the creepage distance from the working voltage (table F.4), for basic insulation up to
//!   2000 m altitude.
//!
//! The tables are read from `data/ipc2221_spacing.toml` and `data/iec60664.toml`, not written
//! here; the user can give a file of the same shape instead. A voltage between two rows takes the
//! higher row, and a distance is rounded up to a whole nanometre.

use std::path::Path;

use ticad_model::Nm;

use super::{positive, CalcError, Volts};

/// The data files compiled into ticad.
const IPC2221_DATA: &str = include_str!("../../data/ipc2221_spacing.toml");
const IPC2221_NAME: &str = "ipc2221_spacing.toml";
const IEC60664_DATA: &str = include_str!("../../data/iec60664.toml");
const IEC60664_NAME: &str = "iec60664.toml";

/// The longest distance a calculator will answer with: ten metres, in millimetres.
const LONGEST_MM: f64 = 1e4;

/// The conductor cases of IPC-2221 table 6-1, in the order of its columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpacingCase {
    Internal,
    ExternalUncoated,
    ExternalUncoatedHighAltitude,
    ExternalPolymerCoated,
    AssemblyConformalCoated,
    LeadUncoated,
    LeadConformalCoated,
}

impl SpacingCase {
    pub const ALL: [SpacingCase; 7] = [
        SpacingCase::Internal,
        SpacingCase::ExternalUncoated,
        SpacingCase::ExternalUncoatedHighAltitude,
        SpacingCase::ExternalPolymerCoated,
        SpacingCase::AssemblyConformalCoated,
        SpacingCase::LeadUncoated,
        SpacingCase::LeadConformalCoated,
    ];

    /// The name a command takes.
    pub fn name(self) -> &'static str {
        match self {
            SpacingCase::Internal => "internal",
            SpacingCase::ExternalUncoated => "external_uncoated",
            SpacingCase::ExternalUncoatedHighAltitude => "external_uncoated_high_altitude",
            SpacingCase::ExternalPolymerCoated => "external_coated",
            SpacingCase::AssemblyConformalCoated => "assembly_coated",
            SpacingCase::LeadUncoated => "lead_uncoated",
            SpacingCase::LeadConformalCoated => "lead_coated",
        }
    }

    /// The column of table 6-1.
    pub fn column(self) -> &'static str {
        ["B1", "B2", "B3", "B4", "A5", "A6", "A7"][self as usize]
    }

    /// The column heading, in words.
    pub fn label(self) -> &'static str {
        match self {
            SpacingCase::Internal => "internal conductors",
            SpacingCase::ExternalUncoated => "external conductors, uncoated, up to 3050 m",
            SpacingCase::ExternalUncoatedHighAltitude => "external conductors, uncoated, above 3050 m",
            SpacingCase::ExternalPolymerCoated => "external conductors, permanent polymer coating",
            SpacingCase::AssemblyConformalCoated => "external conductors, conformal coating over the assembly",
            SpacingCase::LeadUncoated => "component leads and terminations, uncoated, up to 3050 m",
            SpacingCase::LeadConformalCoated => "component leads and terminations, conformal coating",
        }
    }
}

/// The IPC-2221 spacing table.
#[derive(Clone, Debug)]
pub struct Ipc2221Spacing {
    /// Highest voltage of the row, then one spacing in millimetres per case.
    rows: Vec<Vec<f64>>,
    /// Millimetres per volt above the last row, one per case.
    per_volt: Vec<f64>,
}

/// A minimum spacing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spacing {
    pub distance: Nm,
    /// The voltage is above the table, so the per-volt rule was applied.
    pub per_volt: bool,
}

impl Ipc2221Spacing {
    /// The table compiled into ticad.
    pub fn builtin() -> Ipc2221Spacing {
        Ipc2221Spacing::parse(IPC2221_DATA, IPC2221_NAME).expect("the built-in spacing table is checked by its tests")
    }

    /// Read the user's table from `path`.
    pub fn load(path: &Path) -> Result<Ipc2221Spacing, CalcError> {
        Ipc2221Spacing::parse(&read(path)?, &path.display().to_string())
    }

    /// Read a data file of the shape of `data/ipc2221_spacing.toml`; `name` is named in every error.
    pub fn parse(text: &str, name: &str) -> Result<Ipc2221Spacing, CalcError> {
        let table = toml_table(text, name)?;
        let cases = SpacingCase::ALL.len();
        let rows = rows(table.get("rows"), name, "rows", cases + 1)?;
        let per_volt = table
            .get("per_volt")
            .and_then(numbers)
            .filter(|v| v.len() == cases)
            .ok_or_else(|| {
                CalcError(format!("{name}: 'per_volt' must be a list of {cases} numbers, none below zero; correct the file"))
            })?;
        Ok(Ipc2221Spacing { rows, per_volt })
    }

    /// The minimum spacing between conductors that differ by `voltage` (DC or AC peak).
    pub fn spacing(&self, voltage: Volts, case: SpacingCase) -> Result<Spacing, CalcError> {
        let v = positive("the voltage", voltage.0)?;
        let column = case as usize;
        let (mm, per_volt) = match self.rows.iter().find(|r| v <= r[0]) {
            Some(row) => (row[column + 1], false),
            None => {
                let last = &self.rows[self.rows.len() - 1];
                (last[column + 1] + (v - last[0]) * self.per_volt[column], true)
            }
        };
        Ok(Spacing { distance: distance(mm)?, per_volt })
    }
}

/// How much conducting pollution the surface collects (IEC 60664-1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PollutionDegree {
    One,
    Two,
    Three,
}

impl PollutionDegree {
    pub fn new(degree: i64) -> Result<PollutionDegree, CalcError> {
        match degree {
            1 => Ok(PollutionDegree::One),
            2 => Ok(PollutionDegree::Two),
            3 => Ok(PollutionDegree::Three),
            4 => Err(CalcError(
                "pollution degree 4 has no table values; protect the surface by an enclosure or coating and use degree 3 or lower".into(),
            )),
            other => Err(CalcError(format!("the pollution degree must be 1, 2 or 3, got {other}"))),
        }
    }

    pub fn number(self) -> u8 {
        self as u8 + 1
    }
}

/// The tracking resistance of the insulating material, by its comparative tracking index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialGroup {
    /// CTI of 600 or more.
    I,
    /// CTI from 400 to under 600.
    II,
    /// CTI from 175 to under 400; the usual FR-4.
    IIIa,
    /// CTI from 100 to under 175.
    IIIb,
}

impl MaterialGroup {
    pub fn parse(text: &str) -> Result<MaterialGroup, CalcError> {
        match text.trim().to_ascii_lowercase().as_str() {
            "i" => Ok(MaterialGroup::I),
            "ii" => Ok(MaterialGroup::II),
            "iiia" => Ok(MaterialGroup::IIIa),
            "iiib" => Ok(MaterialGroup::IIIb),
            _ => Err(CalcError(format!("the material group must be i, ii, iiia or iiib, got '{text}'"))),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            MaterialGroup::I => "I",
            MaterialGroup::II => "II",
            MaterialGroup::IIIa => "IIIa",
            MaterialGroup::IIIb => "IIIb",
        }
    }
}

/// Where the equipment sits in the installation (IEC 60664-1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OvervoltageCategory {
    I,
    II,
    III,
    IV,
}

impl OvervoltageCategory {
    pub fn parse(text: &str) -> Result<OvervoltageCategory, CalcError> {
        match text.trim().to_ascii_lowercase().as_str() {
            "i" => Ok(OvervoltageCategory::I),
            "ii" => Ok(OvervoltageCategory::II),
            "iii" => Ok(OvervoltageCategory::III),
            "iv" => Ok(OvervoltageCategory::IV),
            _ => Err(CalcError(format!("the overvoltage category must be i, ii, iii or iv, got '{text}'"))),
        }
    }

    pub fn name(self) -> &'static str {
        ["I", "II", "III", "IV"][self as usize]
    }
}

/// What an insulation is dimensioned for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InsulationInput {
    /// Voltage across the insulation, rms or DC: sets the creepage distance.
    pub working: Volts,
    /// Line-to-neutral voltage of the supply: with the category it sets the impulse voltage.
    pub mains: Volts,
    pub pollution: PollutionDegree,
    pub group: MaterialGroup,
    pub category: OvervoltageCategory,
    /// Use the columns of table F.4 for printed wiring material.
    pub printed: bool,
}

/// The distances of a basic insulation.
#[derive(Clone, Debug, PartialEq)]
pub struct Insulation {
    /// Rated impulse voltage of table F.1.
    pub impulse: Volts,
    pub clearance: Nm,
    pub creepage: Nm,
    pub notes: Vec<String>,
}

/// The IEC 60664-1 tables.
#[derive(Clone, Debug)]
pub struct Iec60664 {
    name: String,
    impulse: Vec<Vec<f64>>,
    clearance: Vec<Vec<f64>>,
    creepage: Vec<Vec<f64>>,
}

impl Iec60664 {
    /// The tables compiled into ticad.
    pub fn builtin() -> Iec60664 {
        Iec60664::parse(IEC60664_DATA, IEC60664_NAME).expect("the built-in insulation tables are checked by their tests")
    }

    /// Read the user's tables from `path`.
    pub fn load(path: &Path) -> Result<Iec60664, CalcError> {
        Iec60664::parse(&read(path)?, &path.display().to_string())
    }

    /// Read a data file of the shape of `data/iec60664.toml`; `name` is named in every error.
    pub fn parse(text: &str, name: &str) -> Result<Iec60664, CalcError> {
        let table = toml_table(text, name)?;
        let section = |section: &str, width: usize| {
            rows(table.get(section).and_then(|s| s.get("rows")), name, &format!("[{section}] rows"), width)
        };
        Ok(Iec60664 {
            name: name.to_owned(),
            impulse: section("impulse", 5)?,
            clearance: section("clearance", 4)?,
            creepage: section("creepage", 10)?,
        })
    }

    /// The row of `rows` that covers `volts`.
    fn row<'a>(&self, rows: &'a [Vec<f64>], what: &str, volts: f64) -> Result<&'a [f64], CalcError> {
        rows.iter().find(|r| volts <= r[0]).map(Vec::as_slice).ok_or_else(|| {
            CalcError(format!(
                "{what} of {volts} V is above the {} V the table in {} goes to; give a table that covers it",
                rows[rows.len() - 1][0],
                self.name
            ))
        })
    }

    /// Clearance and creepage distance of a basic insulation.
    pub fn insulation(&self, input: &InsulationInput) -> Result<Insulation, CalcError> {
        let working = positive("the working voltage", input.working.0)?;
        let mains = positive("the mains voltage", input.mains.0)?;
        let impulse = self.row(&self.impulse, "a mains voltage", mains)?[1 + input.category as usize];
        let clearance =
            distance(self.row(&self.clearance, "an impulse voltage", impulse)?[1 + input.pollution as usize])?;

        let group_column = match input.group {
            MaterialGroup::I => 0,
            MaterialGroup::II => 1,
            MaterialGroup::IIIa | MaterialGroup::IIIb => 2,
        };
        let column = match input.pollution {
            PollutionDegree::One if input.printed => 1,
            PollutionDegree::Two if input.printed && input.group != MaterialGroup::IIIb => 2,
            PollutionDegree::One => 3,
            PollutionDegree::Two => 4 + group_column,
            PollutionDegree::Three => 7 + group_column,
        };
        let mut creepage = distance(self.row(&self.creepage, "a working voltage", working)?[column])?;

        let mut notes = Vec::new();
        if creepage < clearance {
            creepage = clearance;
            notes.push("the creepage distance is raised to the clearance, below which it may not be".into());
        }
        if input.group == MaterialGroup::IIIb && input.pollution == PollutionDegree::Three && working > 630.0 {
            notes.push("material group IIIb is not recommended at pollution degree 3 above 630 V".into());
        }
        Ok(Insulation { impulse: Volts(impulse), clearance, creepage, notes })
    }
}

/// The text of a user's table file.
fn read(path: &Path) -> Result<String, CalcError> {
    std::fs::read_to_string(path).map_err(|e| {
        CalcError(format!(
            "cannot read the table {}: {e}; give the path of a table file, or leave table= out to use the built-in one",
            path.display()
        ))
    })
}

fn toml_table(text: &str, name: &str) -> Result<toml::Table, CalcError> {
    text.parse().map_err(|e: toml::de::Error| CalcError(format!("{name}: {}", e.message())))
}

/// A list of finite numbers, none below zero.
fn numbers(value: &toml::Value) -> Option<Vec<f64>> {
    value
        .as_array()?
        .iter()
        .map(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)).filter(|v| v.is_finite() && *v >= 0.0))
        .collect()
}

/// A table of rows of `width` numbers whose first column rises; `what` names it in an error.
fn rows(value: Option<&toml::Value>, name: &str, what: &str, width: usize) -> Result<Vec<Vec<f64>>, CalcError> {
    let list = value
        .and_then(toml::Value::as_array)
        .filter(|l| !l.is_empty())
        .ok_or_else(|| CalcError(format!("{name}: needs a list '{what}' of at least one row; add it to the file")))?;
    let mut out: Vec<Vec<f64>> = Vec::with_capacity(list.len());
    for (i, row) in list.iter().enumerate() {
        let row = numbers(row)
            .filter(|r| r.len() == width && out.last().is_none_or(|last| r[0] > last[0]))
            .ok_or_else(|| {
                CalcError(format!(
                    "{name}: {what}, row {} must be {width} numbers, none below zero, starting with a voltage above the row before; correct the file",
                    i + 1
                ))
            })?;
        out.push(row);
    }
    Ok(out)
}

/// `mm` as a board length, rounded up.
fn distance(mm: f64) -> Result<Nm, CalcError> {
    if !(0.0..=LONGEST_MM).contains(&mm) {
        return Err(CalcError("the spacing for this voltage is over ten metres; check the voltage".into()));
    }
    // The tolerance keeps the error of binary fractions from adding a nanometre.
    Ok((mm * 1e6 - 1e-3).ceil() as Nm)
}
