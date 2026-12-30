//! Test data from the designated test points: the test point report (REQ_OUT_085) and the probe
//! location files for in-circuit and flying-probe test (REQ_OUT_086, ARCH_OUT_011).
//!
//! A test point is a pad with the test point fabrication property or a via with a test point mark.
//! Its `side` is the side of the mark; its `access` is the sides where a probe can touch it, that
//! is where it has copper (after unused-layer removal) and a solder mask opening. Coordinates are top view, relative to the
//! `origin` setting, with Y increasing upward (`{y}` in a column template is Y downward).
//!
//! Probe limits are not checked here: that is the job of the manufacturability checks.

use std::collections::{BTreeMap, BTreeSet};

use crate::framework::{Generator, OutputSink, Schema, SettingKind, Settings, Snapshot};
use crate::gerber::writer::fab_conn;
use crate::natural_key;
use crate::origin::{relative_point, resolve_placement_origin, OutputOrigin};
use crate::outputs::{cell, Quote};
use ticad_geom::ItemRef;
use ticad_model::layer::LayerId;
use ticad_model::padstack::TestPointKind;
use ticad_model::units::{Nm, Point};
use ticad_model::{Board, NetId};
use ticad_rules::{Resolver, Side};

/// The two outer sides, in output order.
const SIDES: [Side; 2] = [Side::Top, Side::Bottom];

fn side_index(side: Side) -> usize {
    matches!(side, Side::Bottom) as usize
}

fn side_name(side: usize) -> &'static str {
    ["top", "bottom"][side]
}

/// One designated test point. Arrays are indexed by side (top, bottom).
struct TestSite {
    net: NetId,
    reference: String,
    pad: String,
    via: bool,
    usage: TestPointKind,
    pos: Point,
    side: usize,
    size: [(Nm, Nm); 2],
    access: [bool; 2],
}

impl TestSite {
    fn access_name(&self) -> &'static str {
        match self.access {
            [true, true] => "both",
            [true, false] => "top",
            [false, true] => "bottom",
            [false, false] => "none",
        }
    }
}

/// Every test point of the board, ordered by net, reference, pad, position and side.
fn test_points(board: &Board) -> Vec<TestSite> {
    let resolver = Resolver::new(board);
    // Only unused-layer removal needs connectivity to tell where the copper is.
    let conn = fab_conn(board);
    let cu = [LayerId::F_CU, LayerId::B_CU];
    let open = |item: ItemRef, side: Side| {
        ticad_conn::copper_on(board, item, cu[side_index(side)], conn.as_ref())
            && !resolver.mask_opening(board, item, side).is_empty()
    };
    let mut out = Vec::new();
    for (fi, f) in board.footprints.iter().enumerate() {
        for (pi, p) in f.pads.iter().enumerate() {
            let Some(mark) = p.test_point() else { continue };
            let item = ItemRef::Pad { fp: fi as u32, pad: pi as u32 };
            out.push(TestSite {
                net: p.net,
                reference: f.reference.clone(),
                pad: p.number.clone(),
                via: false,
                usage: mark.kind,
                pos: p.pos,
                side: (mark.layer == LayerId::B_CU) as usize,
                size: cu.map(|l| p.size_on(l)),
                access: SIDES.map(|s| open(item, s)),
            });
        }
    }
    for (vi, v) in board.vias.iter().enumerate() {
        let Some(mark) = v.padstack.test_point else { continue };
        out.push(TestSite {
            net: v.net,
            reference: String::new(),
            pad: String::new(),
            via: true,
            usage: mark.kind,
            pos: v.pos,
            side: (mark.layer == LayerId::B_CU) as usize,
            size: cu.map(|l| (v.size_on(l), v.size_on(l))),
            access: SIDES.map(|s| open(ItemRef::Via(vi as u32), s)),
        });
    }
    out.sort_by_cached_key(|p| {
        (
            natural_key(board.net_name(p.net)),
            // `N1` and `N01` have equal natural keys, and a net's points must stay together.
            board.net_name(p.net).to_owned(),
            natural_key(&p.reference),
            natural_key(&p.pad),
            (p.pos.x, p.pos.y),
            p.side,
        )
    });
    out
}

fn mm(n: Nm) -> f64 {
    n as f64 / 1e6
}

fn origin_point(board: &Board, settings: &Settings) -> Result<Point, String> {
    Ok(resolve_placement_origin(board, OutputOrigin::from_settings(settings)?))
}

/// The `separator` and `quote` settings.
fn csv_style(settings: &Settings) -> Result<(&str, Quote), String> {
    let quote = match settings.get_str("quote").unwrap_or("needed") {
        "always" => Quote::Always,
        "needed" => Quote::Needed,
        "never" => Quote::Never,
        other => return Err(format!("setting `quote`: unknown quote mode `{other}` (expected always, needed or never)")),
    };
    Ok((settings.get_str("separator").unwrap_or(","), quote))
}

fn csv_line<S: AsRef<str>>(cells: &[S], separator: &str, quote: Quote) -> Result<String, String> {
    let cells = cells
        .iter()
        .map(|c| cell(c.as_ref(), separator, quote))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(cells.join(separator) + "\n")
}

/// The report columns used when the `columns` setting is absent.
const COLUMNS: [(&str, &str); 11] = [
    ("Side", "{side}"),
    ("Net", "{net}"),
    ("Reference", "{ref}"),
    ("Pad", "{pad}"),
    ("Type", "{type}"),
    ("Usage", "{usage}"),
    ("X (mm)", "{x:.4}"),
    ("Y (mm)", "{y_up:.4}"),
    ("Pad width (mm)", "{width:.4}"),
    ("Pad height (mm)", "{height:.4}"),
    ("Access", "{access}"),
];

/// Fill one column template for test point `p`. `{{` and `}}` are literal braces.
fn render(template: &str, board: &Board, p: &TestSite, origin: Point) -> Result<String, String> {
    let rel = relative_point(p.pos, origin);
    let (width, height) = p.size[p.side];
    let mut out = String::new();
    let mut rest = template;
    while let Some(at) = rest.find(['{', '}']) {
        out.push_str(&rest[..at]);
        let brace = &rest[at..at + 1];
        rest = &rest[at + 1..];
        if rest.starts_with(brace) {
            out.push_str(brace);
            rest = &rest[1..];
            continue;
        }
        let end = match rest.find('}') {
            Some(end) if brace == "{" => end,
            _ => return Err(format!("unmatched {brace} in \"{template}\"")),
        };
        let inner = &rest[..end];
        rest = &rest[end + 1..];
        let (key, arg) = inner.split_once(':').map_or((inner, None), |(k, a)| (k, Some(a)));
        let bad = || format!("unknown placeholder {{{inner}}} in \"{template}\"");
        let number = |v: f64| match arg {
            None => Ok(v.to_string()),
            Some(a) => {
                let precision: u8 = a.strip_prefix('.').and_then(|d| d.parse().ok()).ok_or_else(bad)?;
                Ok::<_, String>(format!("{v:.*}", precision as usize))
            }
        };
        let value = match (key, arg) {
            ("x", _) => number(mm(rel.x))?,
            ("y", _) => number(mm(rel.y))?,
            ("y_up", _) => number(mm(-rel.y))?,
            ("width", _) => number(mm(width))?,
            ("height", _) => number(mm(height))?,
            ("size", _) => number(mm(width.min(height)))?,
            ("side", None) => side_name(p.side).to_owned(),
            ("side", Some(a)) => {
                let (top, bottom) = a.split_once('|').ok_or_else(bad)?;
                [top, bottom][p.side].to_owned()
            }
            ("net", None) => board.net_name(p.net).to_owned(),
            ("ref", None) => p.reference.clone(),
            ("pad", None) => p.pad.clone(),
            ("type", None) => (if p.via { "via" } else { "pad" }).to_owned(),
            ("usage", None) => match p.usage {
                TestPointKind::Fabrication => "fabrication".to_owned(),
                TestPointKind::Assembly => "assembly".to_owned(),
            },
            ("access", None) => p.access_name().to_owned(),
            _ => return Err(bad()),
        };
        out.push_str(&value);
    }
    out.push_str(rest);
    Ok(out)
}

/// Generator of the test point report, `<name>-testpoints.csv`.
pub struct TestPointReportGenerator;

impl Generator for TestPointReportGenerator {
    fn id(&self) -> &str {
        "testpoint_report"
    }

    fn settings(&self) -> Schema {
        Schema::new()
            .field("file", SettingKind::Text, "Output file name; {board} is the board name")
            .field("columns", SettingKind::Any, "List of [header, template] column pairs")
            .field("separator", SettingKind::Text, "Column separator")
            .field("quote", SettingKind::Text, "Quoting mode: always | needed | never")
            .field("origin", SettingKind::Text, "Coordinate origin: absolute (default), user, aux, placement or drill")
    }

    fn generate(&self, snapshot: &Snapshot, settings: &Settings, sink: &mut OutputSink) -> Result<(), String> {
        let board = &snapshot.board;
        let columns: Vec<(String, String)> = match settings.get("columns") {
            Some(v) => v
                .clone()
                .try_into()
                .map_err(|e| format!("`columns` expects [header, template] pairs: {e}"))?,
            None => COLUMNS.iter().map(|(h, t)| (h.to_string(), t.to_string())).collect(),
        };
        let (separator, quote) = csv_style(settings)?;
        let origin = origin_point(board, settings)?;
        let headers: Vec<&str> = columns.iter().map(|(h, _)| h.as_str()).collect();
        let mut text = csv_line(&headers, separator, quote)?;
        for p in test_points(board) {
            let cells = columns
                .iter()
                .map(|(_, t)| render(t, board, &p, origin))
                .collect::<Result<Vec<_>, _>>()?;
            text.push_str(&csv_line(&cells, separator, quote)?);
        }
        let file = settings.get_str("file").unwrap_or("{board}-testpoints.csv");
        sink.push_text(file.replace("{board}", &snapshot.name), text);
        Ok(())
    }
}

/// Parse the `probe_types` setting, `"<smallest pad size in mm>:<probe type>"` per entry, sorted
/// by pad size.
fn probe_types(settings: &Settings) -> Result<Vec<(Nm, String)>, String> {
    let mut types = Vec::new();
    for entry in settings.get_str_list("probe_types").unwrap_or_default() {
        let parsed = entry.split_once(':').and_then(|(size, name)| {
            let size: f64 = size.trim().parse().ok()?;
            let name = name.trim();
            (size.is_finite() && (0.0..=1000.0).contains(&size) && !name.is_empty())
                .then(|| ((size * 1e6).round() as Nm, name.to_owned()))
        });
        types.push(parsed.ok_or_else(|| format!("invalid probe type `{entry}`: expected `<pad size in mm>:<name>`"))?);
    }
    types.sort();
    if types.windows(2).any(|w| w[0].0 == w[1].0) {
        return Err("`probe_types` lists a pad size twice".to_owned());
    }
    Ok(types)
}

/// One probe: a test point and the side it is touched from.
struct Probe<'a> {
    point: &'a TestSite,
    side: usize,
    size: Nm,
    kind: &'a str,
}

/// The probe for `point` from an allowed side, the side of its mark first; or why it has none.
fn probe<'a>(point: &'a TestSite, allowed: [bool; 2], types: &'a [(Nm, String)]) -> Result<Probe<'a>, Uncovered> {
    if point.access == [false, false] {
        return Err(Uncovered::Inaccessible);
    }
    let mut failure = Uncovered::OtherSide;
    for side in [point.side, 1 - point.side] {
        if !(allowed[side] && point.access[side]) {
            continue;
        }
        let size = point.size[side].0.min(point.size[side].1);
        if types.is_empty() {
            return Ok(Probe { point, side, size, kind: "" });
        }
        if let Some((_, kind)) = types.iter().rev().find(|(min, _)| *min <= size) {
            return Ok(Probe { point, side, size, kind });
        }
        failure = Uncovered::NoProbeType;
    }
    Err(failure)
}

/// Why a net has no probe. The order is by how close the net came to having one: the closest
/// reason among a net's test points is the one reported.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Uncovered {
    NoTestPoint,
    Inaccessible,
    OtherSide,
    NoProbeType,
}

impl Uncovered {
    fn reason(self) -> &'static str {
        match self {
            Uncovered::NoTestPoint => "no test point",
            Uncovered::Inaccessible => "no accessible side",
            Uncovered::OtherSide => "not accessible on the selected side",
            Uncovered::NoProbeType => "no probe type for the pad size",
        }
    }
}

/// The nets that a pad, via or track is on.
fn used_nets(board: &Board) -> BTreeSet<NetId> {
    let pads = board.footprints.iter().flat_map(|f| f.pads.iter().map(|p| p.net));
    let vias = board.vias.iter().map(|v| v.net);
    let tracks = board.tracks.iter().map(|t| t.net);
    pads.chain(vias).chain(tracks).filter(|n| *n != NetId::NONE).collect()
}

/// Generator of the probe location file, `<name>-probes-<method>.csv` unless the `file` setting
/// says otherwise, and the list of nets without a probe, the same name with `-uncovered` before
/// the extension.
pub struct ProbeLocationGenerator;

impl Generator for ProbeLocationGenerator {
    fn id(&self) -> &str {
        "probe_locations"
    }

    fn settings(&self) -> Schema {
        Schema::new()
            .field("file", SettingKind::Text, "Output file name; {board} is the board name, {method} the test method")
            .field("method", SettingKind::Text, "Test method: ict (default) or flying_probe")
            .field("per", SettingKind::Text, "One probe per net (ict default) or per point (flying_probe default)")
            .field("side", SettingKind::Text, "Sides to probe: both (default), top or bottom")
            .field("probe_types", SettingKind::TextList, "Probe type table: `<smallest pad size in mm>:<name>` per entry")
            .field("separator", SettingKind::Text, "Column separator")
            .field("quote", SettingKind::Text, "Quoting mode: always | needed | never")
            .field("origin", SettingKind::Text, "Coordinate origin: absolute (default), user, aux, placement or drill")
    }

    fn generate(&self, snapshot: &Snapshot, settings: &Settings, sink: &mut OutputSink) -> Result<(), String> {
        let board = &snapshot.board;
        let (method, default_per) = match settings.get_str("method").unwrap_or("ict") {
            "ict" => ("ict", "net"),
            "flying_probe" => ("flying-probe", "point"),
            other => return Err(format!("setting `method`: unknown test method `{other}` (expected ict or flying_probe)")),
        };
        let per_net = match settings.get_str("per").unwrap_or(default_per) {
            "net" => true,
            "point" => false,
            other => return Err(format!("setting `per`: unknown value `{other}` (expected net or point)")),
        };
        let allowed = match settings.get_str("side").unwrap_or("both") {
            "both" => [true, true],
            "top" => [true, false],
            "bottom" => [false, true],
            other => return Err(format!("setting `side`: unknown side `{other}` (expected both, top or bottom)")),
        };
        let types = probe_types(settings)?;
        let (separator, quote) = csv_style(settings)?;
        let origin = origin_point(board, settings)?;

        let points = test_points(board);
        let mut missed: BTreeMap<NetId, Uncovered> =
            used_nets(board).into_iter().map(|n| (n, Uncovered::NoTestPoint)).collect();
        let mut probed: BTreeSet<NetId> = BTreeSet::new();
        let mut probes: Vec<Probe> = Vec::new();
        // A test point on no net has nothing to measure.
        for point in points.iter().filter(|p| p.net != NetId::NONE) {
            match probe(point, allowed, &types) {
                Ok(found) => {
                    probed.insert(point.net);
                    // The points of one net are consecutive; per net, the largest pad wins.
                    match probes.last_mut() {
                        Some(last) if per_net && last.point.net == point.net => {
                            if found.size > last.size {
                                *last = found;
                            }
                        }
                        _ => probes.push(found),
                    }
                }
                Err(why) => {
                    let worst = missed.entry(point.net).or_insert(why);
                    *worst = why.max(*worst);
                }
            }
        }

        let header = ["Probe", "Net", "Side", "Reference", "Pad", "X (mm)", "Y (mm)", "Pad size (mm)", "Probe type"];
        let mut text = csv_line(&header, separator, quote)?;
        for (i, p) in probes.iter().enumerate() {
            let rel = relative_point(p.point.pos, origin);
            let cells = [
                (i + 1).to_string(),
                board.net_name(p.point.net).to_owned(),
                side_name(p.side).to_owned(),
                p.point.reference.clone(),
                p.point.pad.clone(),
                format!("{:.4}", mm(rel.x)),
                format!("{:.4}", mm(-rel.y)),
                format!("{:.4}", mm(p.size)),
                p.kind.to_owned(),
            ];
            text.push_str(&csv_line(&cells, separator, quote)?);
        }

        let mut uncovered: Vec<(&str, Uncovered)> = missed
            .iter()
            .filter(|(net, _)| !probed.contains(net))
            .map(|(net, why)| (board.net_name(*net), *why))
            .collect();
        uncovered.sort_by_cached_key(|(name, _)| natural_key(name));
        let mut rest = csv_line(&["Net", "Reason"], separator, quote)?;
        for (name, why) in uncovered {
            rest.push_str(&csv_line(&[name, why.reason()], separator, quote)?);
        }

        let file = settings
            .get_str("file")
            .unwrap_or("{board}-probes-{method}.csv")
            .replace("{method}", method)
            .replace("{board}", &snapshot.name);
        let uncovered_file = match file.rsplit_once('.') {
            Some((stem, extension)) => format!("{stem}-uncovered.{extension}"),
            None => format!("{file}-uncovered"),
        };
        sink.push_text(file, text);
        sink.push_text(uncovered_file, rest);
        Ok(())
    }
}
