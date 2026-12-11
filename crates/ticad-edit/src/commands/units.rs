//! The display unit family: `view.units` sets the unit lengths are read and shown in, and
//! `view.toggle_units` cycles it. Both change editor state only and make no commit.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::units::{DisplayUnits, UnitsHandle};
use ticad_engine::{Engine, Reply};
use ticad_model::numeric::LengthUnit;

/// The unit after `u` in the cycle mm, mil, in, mm. Micrometres are not in the cycle, so they
/// start it again at mm.
fn next_unit(u: LengthUnit) -> LengthUnit {
    match u {
        LengthUnit::Mm => LengthUnit::Mil,
        LengthUnit::Mil => LengthUnit::In,
        LengthUnit::In | LengthUnit::Um => LengthUnit::Mm,
    }
}

fn parse_unit(text: &str) -> Option<LengthUnit> {
    match text.trim() {
        "mm" => Some(LengthUnit::Mm),
        "mil" => Some(LengthUnit::Mil),
        "in" => Some(LengthUnit::In),
        _ => None,
    }
}

/// Set the display unit, and the decimals shown when `precision` is given (0 to 9), else the
/// current decimals are kept.
fn set_unit(units: &UnitsHandle, unit: LengthUnit, precision: Option<i64>) -> Reply {
    let current = units.get().precision;
    let Some(precision) = precision.map_or(Some(current), |p| u32::try_from(p).ok().filter(|p| *p <= 9)) else {
        return Reply::error(format!("view.units: precision must be 0 to 9, got {}", precision.unwrap_or_default()));
    };
    units.set(DisplayUnits::new(unit, precision));
    let reply = match precision {
        p if p == current => Reply::text(format!("display unit {}", unit.suffix())),
        p => Reply::text(format!("display unit {} precision {p}", unit.suffix())),
    };
    reply.with_indicator(format!("Units: {}", unit.suffix()))
}

/// Register `view.units` and `view.toggle_units`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let units = r.units();

    let mut set = CommandSpec::new("view.units", "Set Display Units");
    set.description = "Set the display unit for lengths to mm, mil or in; stored geometry is unchanged.".into();
    set.keywords = vec!["units".into(), "mm".into(), "mil".into(), "inch".into(), "display".into()];
    set.menu = Some("View/Units".into());
    set.example = Some("view.units unit=mil precision=2".into());
    set.read_only = true;
    set.params = vec![ParamSpec::required("unit", ParamType::Text), ParamSpec::optional_keep("precision", ParamType::Int)];
    set.params[1].doc = "Decimals shown, 0 to 9. Omitted: the current precision is kept.".into();
    let set_handle = units.clone();
    r.register(
        set,
        Box::new(move |_, p| match p.str("unit").and_then(parse_unit) {
            Some(u) => set_unit(&set_handle, u, p.int("precision")),
            None => Reply::error(format!("view.units: unit must be mm, mil or in, got '{}'", p.str("unit").unwrap_or_default())),
        }),
    )?;

    let mut toggle = CommandSpec::new("view.toggle_units", "Toggle Display Units");
    toggle.description = "Cycle the display unit for lengths through mm, mil and in.".into();
    toggle.keywords = vec!["units".into(), "toggle".into(), "mm".into(), "mil".into(), "inch".into()];
    toggle.menu = Some("View/Toggle units".into());
    toggle.bindings = vec!["Q".into()];
    toggle.example = Some("view.toggle_units".into());
    toggle.read_only = true;
    r.register(
        toggle,
        Box::new(move |_: &mut Engine, _| {
            let next = next_unit(units.get().unit);
            set_unit(&units, next, None)
        }),
    )?;
    Ok(())
}
