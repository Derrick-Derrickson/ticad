//! Dockable spreadsheet Constraints editor panel (T3.038, REQ_RUL_002,
//! ARCH_UI_016, ARCH_UI_010).
//!
//! Displays nets, net classes, differential pairs, and net groups as rows across
//! four tabs, with columns for the rule values that apply (width, clearance, via,
//! length min/max, pair gap, impedance) and a [`MeasuredColumns`] hook for later
//! tasks. Holds no rule state of its own: table contents are computed off the UI
//! thread from each [`Snapshot`] and edits issue `rule.*` / `netclass.set` /
//! `object.set` commands in one undo step.

use std::cell::RefCell;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use egui::RichText;
use ticad_core::Snapshot;
use ticad_engine::command::Params;
use ticad_engine::Reply;
use ticad_engine::handle::BatchCommand;
use ticad_geom::ItemRef;
use ticad_model::board::{Board, NetClass};
use ticad_model::diffpair::all_pairs;
use ticad_model::netgroup::Member;
use ticad_model::numeric::{parse_length, LengthUnit};
use ticad_model::units::Nm;
use ticad_model::NetId;
use ticad_rules::model::{Rule, RuleKind};
use ticad_rules::resolver::Resolver;
use ticad_rules::scope::Expr;
use ticad_rules::{parse_rules, Subject};

use crate::app::{Shell, ShellState};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tokens::Tokens;
use crate::tr;
use crate::widgets::{
    CellValue, ColumnKind, ItemTable, ItemTableState, RowId, TableColumn, TableModel, TableRow,
};

/// Stable panel identifier used in saved layouts and `panel.show constraints` (UIG-021).
pub const PANEL_ID: &str = "constraints";

const COL_WIDTH: usize = 2;
const COL_CLEARANCE: usize = 3;
const COL_VIA: usize = 4;
const COL_LENGTH_MIN: usize = 5;
const COL_LENGTH_MAX: usize = 6;
const COL_PAIR_GAP: usize = 7;

/// Which object category tab is active in the Constraints panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ConstraintTab {
    #[default]
    Nets,
    NetClasses,
    DiffPairs,
    Groups,
}

impl ConstraintTab {
    const ALL: [Self; 4] = [Self::Nets, Self::NetClasses, Self::DiffPairs, Self::Groups];
}

/// Column descriptor returned by [`MeasuredColumns`].
#[derive(Clone, Debug, PartialEq)]
pub struct MeasuredColumn {
    pub id: String,
    pub title: String,
    pub unit: Option<String>,
    pub kind: ColumnKind,
    pub default_width: f32,
}

/// Extension hook for later tasks that append measured signal values (routed
/// length, delay, impedance, margins) to the Constraints spreadsheet.
pub trait MeasuredColumns: Send + Sync {
    fn columns(&self, tab: ConstraintTab) -> Vec<MeasuredColumn>;
    fn values(&self, tab: ConstraintTab, row_name: &str) -> Vec<CellValue>;
}

#[derive(Clone, PartialEq, Eq)]
struct ConstraintsKey {
    snapshot_rev: u64,
    board_ptr: usize,
    rules_hash: u64,
    tab: ConstraintTab,
    unit: LengthUnit,
    locale: String,
    measured_rev: u64,
}

#[derive(Clone)]
struct ComputedConstraints {
    tab: ConstraintTab,
    model: Arc<TableModel>,
    row_names: Vec<String>,
}

struct ComputeRequest {
    request_gen: u64,
    snapshot: Arc<Snapshot>,
    tab: ConstraintTab,
    unit: LengthUnit,
    measured: Option<Arc<dyn MeasuredColumns>>,
    version: u64,
    ctx: egui::Context,
}

struct ComputeResult {
    request_gen: u64,
    computed: ComputedConstraints,
}

#[derive(Default)]
struct WorkerQueue {
    pending: Option<ComputeRequest>,
    shutdown: bool,
}

struct ConstraintsWorker {
    queue: Arc<(Mutex<WorkerQueue>, Condvar)>,
    active_gen: Arc<AtomicU64>,
    rx: Receiver<ComputeResult>,
    thread: Option<JoinHandle<()>>,
}

impl ConstraintsWorker {
    fn new() -> Self {
        let queue = Arc::new((Mutex::new(WorkerQueue::default()), Condvar::new()));
        let active_gen = Arc::new(AtomicU64::new(0));
        let (tx, rx) = mpsc::channel();

        let q = Arc::clone(&queue);
        let gen_ref = Arc::clone(&active_gen);
        let thread = std::thread::spawn(move || {
            let (lock, cvar) = &*q;
            loop {
                let req = {
                    let mut guard = lock.lock().unwrap();
                    while guard.pending.is_none() && !guard.shutdown {
                        guard = cvar.wait(guard).unwrap();
                    }
                    if guard.shutdown {
                        return;
                    }
                    guard.pending.take()
                };
                let Some(req) = req else {
                    continue;
                };
                if gen_ref.load(Ordering::Relaxed) != req.request_gen {
                    continue;
                }
                let computed = build_constraints_table(&req);
                if gen_ref.load(Ordering::Relaxed) != req.request_gen {
                    continue;
                }
                let _ = tx.send(ComputeResult {
                    request_gen: req.request_gen,
                    computed,
                });
                req.ctx.request_repaint();
            }
        });

        Self {
            queue,
            active_gen,
            rx,
            thread: Some(thread),
        }
    }

    fn submit(
        &self,
        snapshot: Arc<Snapshot>,
        tab: ConstraintTab,
        unit: LengthUnit,
        measured: Option<Arc<dyn MeasuredColumns>>,
        version: u64,
        ctx: egui::Context,
    ) -> u64 {
        let next_gen = self.active_gen.fetch_add(1, Ordering::Relaxed) + 1;
        let (lock, cvar) = &*self.queue;
        let mut guard = lock.lock().unwrap();
        guard.pending = Some(ComputeRequest {
            request_gen: next_gen,
            snapshot,
            tab,
            unit,
            measured,
            version,
            ctx,
        });
        cvar.notify_one();
        next_gen
    }

    fn poll(&self, expected_gen: u64) -> Option<ComputedConstraints> {
        let mut latest = None;
        while let Ok(res) = self.rx.try_recv() {
            if res.request_gen == expected_gen {
                latest = Some(res.computed);
            }
        }
        latest
    }
}

impl Drop for ConstraintsWorker {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.queue;
        {
            let mut guard = lock.lock().unwrap();
            guard.shutdown = true;
            guard.pending = None;
            cvar.notify_all();
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

fn hash_rules(board: &Board) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    board.custom_rules.hash(&mut h);
    board.rules.clearance.hash(&mut h);
    board.rules.track_width.hash(&mut h);
    board.rules.via_size.hash(&mut h);
    board.rules.via_drill.hash(&mut h);
    for c in board.rules.netclasses() {
        c.name.hash(&mut h);
        c.clearance.hash(&mut h);
        c.track_width.hash(&mut h);
        c.via_diameter.hash(&mut h);
        c.via_drill.hash(&mut h);
        c.diff_pair_gap.hash(&mut h);
        c.diff_pair_width.hash(&mut h);
    }
    board.diff_pairs.len().hash(&mut h);
    board.net_groups.groups.len().hash(&mut h);
    h.finish()
}

fn format_unit_number(nm: Nm, unit: LengthUnit) -> (f64, String) {
    let u = unit.nm() as f64;
    let val = nm as f64 / u;
    let decimals = match unit {
        LengthUnit::Mm | LengthUnit::In => 3,
        LengthUnit::Mil | LengthUnit::Um => 1,
    };
    (val, format!("{val:.decimals$}"))
}

/// Format a rule value, marking inherited values with parentheses so explicit vs
/// inherited is never conveyed by colour alone (UIG-045).
fn length_cell(nm: Option<Nm>, explicit: bool, unit: LengthUnit) -> CellValue {
    let Some(nm) = nm else {
        return CellValue::Text("—".into());
    };
    let (value, formatted) = format_unit_number(nm, unit);
    let display = if explicit {
        formatted
    } else {
        format!("({formatted})")
    };
    CellValue::Number { value, display }
}

fn via_cell(dia: Option<Nm>, drill: Option<Nm>, explicit: bool, unit: LengthUnit) -> CellValue {
    match (dia, drill) {
        (Some(d), Some(h)) => {
            let (_, ds) = format_unit_number(d, unit);
            let (_, hs) = format_unit_number(h, unit);
            let raw = format!("{ds}/{hs}");
            let display = if explicit { raw } else { format!("({raw})") };
            CellValue::Text(display)
        }
        (Some(d), None) => {
            let (_, ds) = format_unit_number(d, unit);
            let display = if explicit { ds } else { format!("({ds})") };
            CellValue::Text(display)
        }
        _ => CellValue::Text("—".into()),
    }
}

fn expr_targets_scope(expr: &Expr, tab: ConstraintTab, name: &str) -> bool {
    match expr {
        Expr::Bin(box_a, op, box_b) if op == "==" => match (tab, &**box_a, &**box_b) {
            (ConstraintTab::Nets, Expr::Prop('A', p), Expr::Str(s))
            | (ConstraintTab::Nets, Expr::Str(s), Expr::Prop('A', p))
                if p == "NetName" =>
            {
                s == name
            }
            (ConstraintTab::NetClasses, Expr::Prop('A', p), Expr::Str(s))
            | (ConstraintTab::NetClasses, Expr::Str(s), Expr::Prop('A', p))
                if p == "NetClass" =>
            {
                s == name
            }
            (ConstraintTab::DiffPairs, Expr::Prop('A', p), Expr::Str(s))
            | (ConstraintTab::DiffPairs, Expr::Str(s), Expr::Prop('A', p))
                if p == "DiffPair" =>
            {
                s == name
            }
            (ConstraintTab::Groups, Expr::Prop('A', p), Expr::Str(s))
            | (ConstraintTab::Groups, Expr::Str(s), Expr::Prop('A', p))
                if p == "NetGroup" =>
            {
                s == name
            }
            _ => false,
        },
        Expr::Call('A', fn_name, args)
            if tab == ConstraintTab::DiffPairs && fn_name == "inDiffPair" =>
        {
            matches!(args.first(), Some(Expr::Str(s)) if s == name)
        }
        Expr::Call('A', fn_name, args)
            if tab == ConstraintTab::Groups && fn_name == "inNetGroup" =>
        {
            matches!(args.first(), Some(Expr::Str(s)) if s == name)
        }
        _ => false,
    }
}

fn explicit_rules_for<'a>(
    rs: &'a [Rule],
    tab: ConstraintTab,
    name: &str,
    kind: &RuleKind,
) -> Vec<&'a Rule> {
    rs.iter()
        .filter(|r| {
            r.enabled
                && &r.kind == kind
                && r.condition
                    .as_ref()
                    .is_some_and(|c| expr_targets_scope(c, tab, name))
        })
        .collect()
}

fn explicit_rule_for<'a>(
    rs: &'a [Rule],
    tab: ConstraintTab,
    name: &str,
    kind: &RuleKind,
) -> Option<&'a Rule> {
    explicit_rules_for(rs, tab, name, kind).into_iter().last()
}

fn explicit_rule_nm(
    rs: &[Rule],
    tab: ConstraintTab,
    name: &str,
    kind: &RuleKind,
    board: &Board,
) -> Option<Nm> {
    let r = explicit_rule_for(rs, tab, name, kind)?;
    let v = r.value_on(kind, None, board)?;
    v.preferred().or(v.min).or(v.max)
}

fn explicit_length_limits(
    rs: &[Rule],
    tab: ConstraintTab,
    name: &str,
    board: &Board,
) -> (Option<Nm>, Option<Nm>) {
    let mut min_v = None;
    let mut max_v = None;
    for r in rs.iter() {
        if !r.enabled || r.kind != RuleKind::Length {
            continue;
        }
        if !r
            .condition
            .as_ref()
            .is_some_and(|c| expr_targets_scope(c, tab, name))
        {
            continue;
        }
        if let Some(v) = r.value_on(&RuleKind::Length, None, board) {
            if v.min.is_some() {
                min_v = v.min;
            }
            if v.max.is_some() {
                max_v = v.max;
            }
        }
    }
    (min_v, max_v)
}

fn columns_for(
    tab: ConstraintTab,
    unit: LengthUnit,
    measured: Option<&Arc<dyn MeasuredColumns>>,
) -> Vec<TableColumn> {
    let u = unit.suffix().to_owned();
    let (name_title, ctx_title) = match tab {
        ConstraintTab::Nets => (
            tr!("constraints-col-net", context: "Net column header"),
            tr!("constraints-col-class", context: "Net class column header"),
        ),
        ConstraintTab::NetClasses => (
            tr!("constraints-col-class", context: "Net class column header"),
            tr!("constraints-col-patterns", context: "Net class patterns column header"),
        ),
        ConstraintTab::DiffPairs => (
            tr!("constraints-col-pair", context: "Differential pair column header"),
            tr!("constraints-col-pair-nets", context: "Differential pair nets column header"),
        ),
        ConstraintTab::Groups => (
            tr!("constraints-col-group", context: "Group column header"),
            tr!("constraints-col-members", context: "Group members column header"),
        ),
    };

    let mut cols = vec![
        TableColumn {
            id: "name".into(),
            title: name_title,
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 160.0,
        },
        TableColumn {
            id: "context".into(),
            title: ctx_title,
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 130.0,
        },
        TableColumn {
            id: "width".into(),
            title: tr!("constraints-col-width", context: "Track width column header"),
            unit: Some(u.clone()),
            kind: ColumnKind::Number,
            editable: true,
            default_width: 90.0,
        },
        TableColumn {
            id: "clearance".into(),
            title: tr!("constraints-col-clearance", context: "Clearance column header"),
            unit: Some(u.clone()),
            kind: ColumnKind::Number,
            editable: true,
            default_width: 95.0,
        },
        TableColumn {
            id: "via".into(),
            title: tr!("constraints-col-via", context: "Via diameter/drill column header"),
            unit: Some(u.clone()),
            kind: ColumnKind::Text,
            editable: true,
            default_width: 115.0,
        },
        TableColumn {
            id: "length_min".into(),
            title: tr!("constraints-col-length-min", context: "Minimum length column header"),
            unit: Some(u.clone()),
            kind: ColumnKind::Number,
            editable: true,
            default_width: 95.0,
        },
        TableColumn {
            id: "length_max".into(),
            title: tr!("constraints-col-length-max", context: "Maximum length column header"),
            unit: Some(u.clone()),
            kind: ColumnKind::Number,
            editable: true,
            default_width: 95.0,
        },
        TableColumn {
            id: "pair_gap".into(),
            title: tr!("constraints-col-pair-gap", context: "Differential pair gap column header"),
            unit: Some(u),
            kind: ColumnKind::Number,
            editable: true,
            default_width: 90.0,
        },
        TableColumn {
            id: "impedance".into(),
            title: tr!("constraints-col-impedance", context: "Target impedance column header"),
            unit: Some("Ω".into()),
            kind: ColumnKind::Number,
            editable: false,
            default_width: 95.0,
        },
    ];

    if let Some(hook) = measured {
        for mc in hook.columns(tab) {
            cols.push(TableColumn {
                id: mc.id,
                title: mc.title,
                unit: mc.unit,
                kind: mc.kind,
                editable: false,
                default_width: mc.default_width,
            });
        }
    }

    cols
}

fn net_id_by_name(board: &Board, name: &str) -> Option<NetId> {
    board
        .nets
        .iter()
        .position(|n| n == name)
        .map(|i| NetId(i as u32))
}

struct RowBuildCtx<'a> {
    board: &'a Board,
    rs: &'a [Rule],
    resolver: &'a Resolver,
    tab: ConstraintTab,
    unit: LengthUnit,
    measured: Option<&'a Arc<dyn MeasuredColumns>>,
}

fn build_row_cells_for_subject(
    ctx: &RowBuildCtx<'_>,
    row_name: &str,
    context_text: String,
    subject_net: Option<NetId>,
    class_override: Option<&NetClass>,
) -> Vec<CellValue> {
    let board = ctx.board;
    let rs = ctx.rs;
    let resolver = ctx.resolver;
    let tab = ctx.tab;
    let unit = ctx.unit;
    let measured = ctx.measured;
    let subj = Subject {
        item: ItemRef::Track(u32::MAX),
        net: subject_net.unwrap_or(NetId(0)),
        prims: &[],
    };

    // Width
    let exp_width = explicit_rule_nm(rs, tab, row_name, &RuleKind::TrackWidth, board)
        .or_else(|| class_override.and_then(|c| c.track_width));
    let width_val = exp_width.or_else(|| {
        resolver
            .value(board, &RuleKind::TrackWidth, subj, None)
            .preferred()
            .or(Some(board.rules.track_width))
    });

    // Clearance
    let exp_clr = explicit_rule_nm(rs, tab, row_name, &RuleKind::Clearance, board)
        .or_else(|| class_override.and_then(|c| c.clearance));
    let clr_val = exp_clr.or_else(|| {
        resolver
            .value(board, &RuleKind::Clearance, subj, None)
            .min
            .or(Some(board.rules.clearance))
    });

    // Via
    let exp_via_dia = explicit_rule_nm(rs, tab, row_name, &RuleKind::ViaDiameter, board)
        .or_else(|| class_override.and_then(|c| c.via_diameter));
    let exp_via_drill = explicit_rule_nm(rs, tab, row_name, &RuleKind::HoleSize, board)
        .or_else(|| class_override.and_then(|c| c.via_drill));
    let via_explicit = exp_via_dia.is_some() || exp_via_drill.is_some();
    let style = resolver.via_style(board, subj);
    let via_dia = exp_via_dia.or(Some(style.size));
    let via_drill = exp_via_drill.or(Some(style.drill));

    // Length min / max
    let (exp_lmin, exp_lmax) = explicit_length_limits(rs, tab, row_name, board);
    let len_res = resolver.value(board, &RuleKind::Length, subj, None);
    let lmin_val = exp_lmin.or(len_res.min);
    let lmax_val = exp_lmax.or(len_res.max);

    // Pair gap
    let exp_gap = explicit_rule_nm(rs, tab, row_name, &RuleKind::DiffPairGap, board)
        .or_else(|| class_override.and_then(|c| c.diff_pair_gap));
    let gap_val = exp_gap.or_else(|| {
        resolver
            .value(board, &RuleKind::DiffPairGap, subj, None)
            .preferred()
    });

    // Impedance (groundwork: read custom `impedance` rule if present, otherwise unset)
    let imp_kind = RuleKind::Other("impedance".into());
    let exp_imp = explicit_rule_nm(rs, tab, row_name, &imp_kind, board);
    let imp_cell = match exp_imp {
        Some(v) => {
            let ohms = v as f64 / 1_000_000.0;
            CellValue::Number {
                value: ohms,
                display: format!("{ohms:.1}"),
            }
        }
        None => CellValue::Text("—".into()),
    };

    let mut cells = vec![
        CellValue::Text(row_name.to_owned()),
        CellValue::Text(context_text),
        length_cell(width_val, exp_width.is_some(), unit),
        length_cell(clr_val, exp_clr.is_some(), unit),
        via_cell(via_dia, via_drill, via_explicit, unit),
        length_cell(lmin_val, exp_lmin.is_some(), unit),
        length_cell(lmax_val, exp_lmax.is_some(), unit),
        length_cell(gap_val, exp_gap.is_some(), unit),
        imp_cell,
    ];

    if let Some(hook) = measured {
        cells.extend(hook.values(tab, row_name));
    }

    cells
}

fn build_constraints_table(req: &ComputeRequest) -> ComputedConstraints {
    let board = &req.snapshot.board;
    let rs = parse_rules(&board.custom_rules);
    let resolver = Resolver::new(board);
    let ctx = RowBuildCtx {
        board,
        rs: &rs,
        resolver: &resolver,
        tab: req.tab,
        unit: req.unit,
        measured: req.measured.as_ref(),
    };
    let columns = columns_for(req.tab, req.unit, req.measured.as_ref());
    let mut rows = Vec::new();
    let mut row_names = Vec::new();

    match req.tab {
        ConstraintTab::Nets => {
            let mut nets: Vec<(usize, &str)> = board
                .nets
                .iter()
                .enumerate()
                .skip(1)
                .filter(|(_, name)| !name.is_empty())
                .map(|(i, name)| (i, name.as_str()))
                .collect();
            nets.sort_by_key(|a| a.1.to_ascii_lowercase());
            for (idx, name) in nets {
                let net_id = NetId(idx as u32);
                let class_name = board
                    .netclass_for(net_id)
                    .map_or_else(|| "Default".to_owned(), |c| c.name.clone());
                let cells = build_row_cells_for_subject(
                    &ctx,
                    name,
                    class_name,
                    Some(net_id),
                    None,
                );
                rows.push(TableRow {
                    id: idx as RowId,
                    cells,
                    editable_cells: None,
                });
                row_names.push(name.to_owned());
            }
        }
        ConstraintTab::NetClasses => {
            let mut classes: Vec<NetClass> = board.rules.netclasses().to_vec();
            if !classes.iter().any(|c| c.name == "Default") {
                classes.insert(
                    0,
                    NetClass {
                        name: "Default".into(),
                        clearance: Some(board.rules.clearance),
                        track_width: Some(board.rules.track_width),
                        via_diameter: Some(board.rules.via_size),
                        via_drill: Some(board.rules.via_drill),
                        diff_pair_gap: None,
                        microvia_diameter: None,
                        microvia_drill: None,
                        diff_pair_width: None,
                        diff_pair_via_gap: None,
                        priority: Some(i64::from(i32::MAX)),
                        patterns: Vec::new(),
                    },
                );
            }
            for (idx, cls) in classes.iter().enumerate() {
                let patterns = if cls.patterns.is_empty() {
                    "—".to_owned()
                } else {
                    cls.patterns.join(", ")
                };
                let cells = build_row_cells_for_subject(
                    &ctx,
                    &cls.name,
                    patterns,
                    None,
                    Some(cls),
                );
                rows.push(TableRow {
                    id: (idx as RowId) + 1,
                    cells,
                    editable_cells: None,
                });
                row_names.push(cls.name.clone());
            }
        }
        ConstraintTab::DiffPairs => {
            let pairs = all_pairs(board);
            for (idx, pair) in pairs.iter().enumerate() {
                let ctx_text = format!("{} / {}", pair.positive, pair.negative);
                let net_id = net_id_by_name(board, &pair.positive)
                    .or_else(|| net_id_by_name(board, &pair.negative));
                let cells = build_row_cells_for_subject(
                    &ctx,
                    &pair.name,
                    ctx_text,
                    net_id,
                    None,
                );
                rows.push(TableRow {
                    id: (idx as RowId) + 1,
                    cells,
                    editable_cells: None,
                });
                row_names.push(pair.name.clone());
            }
        }
        ConstraintTab::Groups => {
            for (idx, grp) in board.net_groups.groups.iter().enumerate() {
                let first_net = grp.members.iter().find_map(|m| match m {
                    Member::Net(n) | Member::PinPair { net: n, .. } => net_id_by_name(board, n),
                    Member::DiffPair(dp) => all_pairs(board)
                        .into_iter()
                        .find(|p| p.name == *dp)
                        .and_then(|p| net_id_by_name(board, &p.positive)),
                });
                let ctx_text = format!("{}", grp.members.len());
                let cells = build_row_cells_for_subject(
                    &ctx,
                    &grp.name,
                    ctx_text,
                    first_net,
                    None,
                );
                rows.push(TableRow {
                    id: (idx as RowId) + 1,
                    cells,
                    editable_cells: None,
                });
                row_names.push(grp.name.clone());
            }
        }
    }

    let empty_message = match req.tab {
        ConstraintTab::Nets => tr!(
            "constraints-empty-nets",
            context: "Empty placeholder on Nets tab of Constraints panel"
        ),
        ConstraintTab::NetClasses => tr!(
            "constraints-empty-classes",
            context: "Empty placeholder on Net Classes tab of Constraints panel"
        ),
        ConstraintTab::DiffPairs => tr!(
            "constraints-empty-pairs",
            context: "Empty placeholder on Differential Pairs tab of Constraints panel"
        ),
        ConstraintTab::Groups => tr!(
            "constraints-empty-groups",
            context: "Empty placeholder on Groups tab of Constraints panel"
        ),
    };

    ComputedConstraints {
        tab: req.tab,
        model: Arc::new(TableModel {
            version: req.version,
            columns,
            rows,
            empty_message,
        }),
        row_names,
    }
}

fn sanitize_rule_token(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    if out.is_empty() {
        out.push_str("item");
    }
    out
}

fn unique_rule_name(rs: &[Rule], prefix: &str) -> String {
    if !rs.iter().any(|r| r.name == prefix) {
        return prefix.to_owned();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{prefix}_{n}");
        if !rs.iter().any(|r| r.name == candidate) {
            return candidate;
        }
        n += 1;
    }
}

fn scope_expr_for(tab: ConstraintTab, name: &str) -> String {
    let escaped = name.replace('\'', "\\'");
    match tab {
        ConstraintTab::Nets => format!("A.NetName == '{escaped}'"),
        ConstraintTab::NetClasses => format!("A.NetClass == '{escaped}'"),
        ConstraintTab::DiffPairs => format!("A.DiffPair == '{escaped}'"),
        ConstraintTab::Groups => format!("A.inNetGroup('{escaped}')"),
    }
}

fn parse_length_mm(raw: &str, default_unit: LengthUnit) -> Option<f64> {
    let cleaned = raw.trim().trim_start_matches('(').trim_end_matches(')').trim();
    if cleaned.is_empty() || cleaned == "-" || cleaned == "—" {
        return None;
    }
    if let Ok(nm) = parse_length(cleaned, default_unit) {
        return Some(nm as f64 / 1_000_000.0);
    }
    cleaned
        .parse::<f64>()
        .ok()
        .map(|v| (v * default_unit.nm() as f64) / 1_000_000.0)
}

fn parse_via_spec(raw: &str, unit: LengthUnit) -> Option<(f64, Option<f64>)> {
    let clean = raw.trim().trim_start_matches('(').trim_end_matches(')');
    if let Some((d, h)) = clean.split_once('/') {
        let dm = parse_length_mm(d, unit)?;
        let hm = parse_length_mm(h, unit)?;
        Some((dm, Some(hm)))
    } else {
        let dm = parse_length_mm(clean, unit)?;
        Some((dm, None))
    }
}

struct ScopedRuleUpdate<'a> {
    kind_str: &'a str,
    rule_kind: RuleKind,
    values: Option<String>,
}

fn apply_scoped_rule_updates(
    state: &mut ShellState,
    rs: &[Rule],
    tab: ConstraintTab,
    row_name: &str,
    updates: &[ScopedRuleUpdate<'_>],
) -> Option<Receiver<Reply>> {
    let tab_tag = match tab {
        ConstraintTab::Nets => "net",
        ConstraintTab::NetClasses => "class",
        ConstraintTab::DiffPairs => "pair",
        ConstraintTab::Groups => "grp",
    };
    let scope_a = scope_expr_for(tab, row_name);
    let mut cmds = Vec::new();
    let mut removing_only = true;

    for u in updates {
        let existing = explicit_rules_for(rs, tab, row_name, &u.rule_kind);
        for r in &existing {
            cmds.push(BatchCommand {
                id: "rule.remove".into(),
                params: Params::new().text("name", &r.name),
                error_context: None,
            });
        }
        if let Some(values) = &u.values {
            removing_only = false;
            let prefix = format!(
                "c_{tab_tag}_{}_{}",
                sanitize_rule_token(row_name),
                u.kind_str
            );
            let target_name = if existing.iter().any(|r| r.name == prefix) {
                prefix
            } else if let Some(first) = existing.first() {
                first.name.clone()
            } else {
                unique_rule_name(rs, &prefix)
            };
            cmds.push(BatchCommand {
                id: "rule.add".into(),
                params: Params::new()
                    .text("name", &target_name)
                    .text("kind", u.kind_str)
                    .text("scope_a", &scope_a)
                    .text("scope_b", "-")
                    .text("values", values),
                error_context: None,
            });
        }
    }

    if cmds.is_empty() {
        return None;
    }
    if cmds.len() == 1 {
        let cmd = cmds.into_iter().next().expect("non-empty");
        state.send_command(&cmd.id, cmd.params);
        None
    } else {
        let title = if removing_only {
            tr!(
                "constraints-commit-clear",
                context: "Undo history title for clearing a constraint in the Constraints panel"
            )
        } else {
            tr!(
                "constraints-commit-set",
                context: "Undo history title for setting a constraint in the Constraints panel"
            )
        };
        Some(state.handle.invoke_batch(title, cmds))
    }
}

/// Dockable spreadsheet Constraints editor panel.
pub struct ConstraintsPanel {
    active_tab: ConstraintTab,
    table_state: ItemTableState,
    table_selection: HashSet<RowId>,
    worker: Option<ConstraintsWorker>,
    cached_key: Option<ConstraintsKey>,
    pending_gen: Option<u64>,
    model_version: u64,
    computed: Option<ComputedConstraints>,
    measured: Option<Arc<dyn MeasuredColumns>>,
    measured_rev: u64,
    pending_batches: RefCell<Vec<Receiver<Reply>>>,
}

impl Default for ConstraintsPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl ConstraintsPanel {
    pub fn new() -> Self {
        Self {
            active_tab: ConstraintTab::Nets,
            table_state: ItemTableState::new(egui::Id::unique("constraints_panel_table")),
            table_selection: HashSet::new(),
            worker: None,
            cached_key: None,
            pending_gen: None,
            model_version: 0,
            computed: None,
            measured: None,
            measured_rev: 0,
            pending_batches: RefCell::new(Vec::new()),
        }
    }

    /// Default placement: hidden on the bottom dock edge.
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Bottom)
    }

    /// Register the Constraints panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    /// Active category tab.
    pub fn active_tab(&self) -> ConstraintTab {
        self.active_tab
    }

    /// Switch the active category tab.
    pub fn set_active_tab(&mut self, tab: ConstraintTab) {
        if self.active_tab != tab {
            self.active_tab = tab;
            self.table_selection.clear();
            self.computed = None;
            self.cached_key = None;
        }
    }

    /// Attach or replace the [`MeasuredColumns`] extension hook.
    pub fn set_measured_columns(&mut self, hook: Option<Arc<dyn MeasuredColumns>>) {
        self.measured = hook;
        self.measured_rev = self.measured_rev.wrapping_add(1);
    }

    /// Whether a background table rebuild is currently in flight.
    pub fn is_computing(&self) -> bool {
        self.pending_gen.is_some()
    }

    /// Current computed table model, if available.
    pub fn current_model(&self) -> Option<Arc<TableModel>> {
        self.computed.as_ref().map(|c| Arc::clone(&c.model))
    }

    /// Range of table entries laid out in the most recent frame.
    pub fn last_rendered_range(&self) -> std::ops::Range<usize> {
        self.table_state.last_rendered_range()
    }

    /// Apply an in-cell edit directly (used by UI and integration tests).
    pub fn apply_cell_edit_for_test(
        &self,
        state: &mut ShellState,
        row_id: RowId,
        col: usize,
        raw_value: &str,
    ) {
        self.dispatch_cell_edit(state, row_id, col, raw_value);
    }

    fn active_unit(state: &ShellState) -> LengthUnit {
        state
            .units_handle
            .as_ref()
            .map_or(LengthUnit::Mm, |u| u.get().unit)
    }

    fn tab_label(tab: ConstraintTab) -> String {
        match tab {
            ConstraintTab::Nets => tr!("constraints-tab-nets", context: "Nets tab in Constraints panel"),
            ConstraintTab::NetClasses => {
                tr!("constraints-tab-classes", context: "Net Classes tab in Constraints panel")
            }
            ConstraintTab::DiffPairs => {
                tr!("constraints-tab-pairs", context: "Differential Pairs tab in Constraints panel")
            }
            ConstraintTab::Groups => tr!("constraints-tab-groups", context: "Groups tab in Constraints panel"),
        }
    }

    fn draw_placeholder(ui: &mut egui::Ui, tokens: &Tokens, msg: &str) {
        ui.centered_and_justified(|ui| {
            let resp = ui.label(
                RichText::new(msg)
                    .font(tokens.text_body.clone())
                    .color(tokens.fg_inactive),
            );
            crate::a11y::label_response(&resp, egui::accesskit::Role::Label, msg);
        });
    }

    fn dispatch_cell_edit(
        &self,
        state: &mut ShellState,
        row_id: RowId,
        col: usize,
        raw_value: &str,
    ) {
        let Some(snapshot) = state.snapshot.as_ref() else {
            return;
        };
        let Some(computed) = self.computed.as_ref() else {
            return;
        };
        if computed.tab != self.active_tab {
            return;
        }
        let Some(row_idx) = computed.model.rows.iter().position(|r| r.id == row_id) else {
            return;
        };
        let Some(row_name) = computed.row_names.get(row_idx) else {
            return;
        };
        let board = &snapshot.board;
        let unit = Self::active_unit(state);
        let rs = parse_rules(&board.custom_rules);
        let trimmed = raw_value.trim();
        let clearing = trimmed.is_empty() || trimmed == "-" || trimmed == "—";

        // Net Classes tab edits NetClass fields directly via netclass.set (or object.set)
        // for Width, Clearance, Via, and Pair Gap.
        if self.active_tab == ConstraintTab::NetClasses
            && matches!(col, COL_WIDTH | COL_CLEARANCE | COL_VIA | COL_PAIR_GAP)
        {
            if !clearing {
                let setting = match col {
                    COL_WIDTH => parse_length_mm(trimmed, unit).map(|mm| format!("width={mm}")),
                    COL_CLEARANCE => {
                        parse_length_mm(trimmed, unit).map(|mm| format!("clearance={mm}"))
                    }
                    COL_PAIR_GAP => {
                        parse_length_mm(trimmed, unit).map(|mm| format!("diffgap={mm}"))
                    }
                    COL_VIA => parse_via_spec(trimmed, unit).map(|(dm, hm)| {
                        let hm = hm.unwrap_or_else(|| {
                            board
                                .rules
                                .netclasses()
                                .iter()
                                .find(|c| c.name == *row_name)
                                .and_then(|c| c.via_drill)
                                .map(|nm| nm as f64 / 1_000_000.0)
                                .unwrap_or(dm * 0.5)
                        });
                        format!("via={dm}/{hm}")
                    }),
                    _ => None,
                };
                if let Some(setting) = setting {
                    if state.board_path.is_some() {
                        state.send_command(
                            "netclass.set",
                            Params::new()
                                .text("name", row_name)
                                .text("settings", &setting),
                        );
                        return;
                    } else if board.rules.netclasses().iter().any(|c| c.name == *row_name) {
                        let prop = match col {
                            COL_WIDTH => parse_length_mm(trimmed, unit)
                                .map(|mm| format!("TrackWidth={mm}mm")),
                            COL_CLEARANCE => parse_length_mm(trimmed, unit)
                                .map(|mm| format!("Clearance={mm}mm")),
                            COL_PAIR_GAP => parse_length_mm(trimmed, unit)
                                .map(|mm| format!("DiffPairGap={mm}mm")),
                            COL_VIA => parse_via_spec(trimmed, unit).map(|(dm, hm)| {
                                if let Some(hm) = hm {
                                    format!("ViaDiameter={dm}mm ViaDrill={hm}mm")
                                } else {
                                    format!("ViaDiameter={dm}mm")
                                }
                            }),
                            _ => None,
                        };
                        if let Some(prop) = prop {
                            state.send_command(
                                "object.set",
                                Params::new()
                                    .text("target", &format!("netclass:{row_name}"))
                                    .text("props", &prop),
                            );
                            return;
                        }
                    }
                }
            } else if board.rules.netclasses().iter().any(|c| c.name == *row_name) {
                let prop = match col {
                    COL_WIDTH => Some("TrackWidth=-"),
                    COL_CLEARANCE => Some("Clearance=-"),
                    COL_PAIR_GAP => Some("DiffPairGap=-"),
                    COL_VIA => Some("ViaDiameter=- ViaDrill=-"),
                    _ => None,
                };
                if let Some(prop) = prop {
                    state.send_command(
                        "object.set",
                        Params::new()
                            .text("target", &format!("netclass:{row_name}"))
                            .text("props", prop),
                    );
                    return;
                }
            }
        }

        // Scoped rule edits via rule.add / rule.remove (one undoable commit).
        if col == COL_VIA {
            if clearing {
                let updates = [
                    ScopedRuleUpdate {
                        kind_str: "via_diameter",
                        rule_kind: RuleKind::ViaDiameter,
                        values: None,
                    },
                    ScopedRuleUpdate {
                        kind_str: "hole_size",
                        rule_kind: RuleKind::HoleSize,
                        values: None,
                    },
                ];
                if let Some(rx) =
                    apply_scoped_rule_updates(state, &rs, self.active_tab, row_name, &updates)
                {
                    self.pending_batches.borrow_mut().push(rx);
                }
                return;
            }
            let Some((dm, hm)) = parse_via_spec(trimmed, unit) else {
                return;
            };
            let mut updates = vec![ScopedRuleUpdate {
                kind_str: "via_diameter",
                rule_kind: RuleKind::ViaDiameter,
                values: Some(format!("min={dm} opt={dm}")),
            }];
            if let Some(hm) = hm {
                updates.push(ScopedRuleUpdate {
                    kind_str: "hole_size",
                    rule_kind: RuleKind::HoleSize,
                    values: Some(format!("min={hm} opt={hm}")),
                });
            }
            if let Some(rx) =
                apply_scoped_rule_updates(state, &rs, self.active_tab, row_name, &updates)
            {
                self.pending_batches.borrow_mut().push(rx);
            }
            return;
        }

        let (kind_str, rule_kind) = match col {
            COL_WIDTH => ("track_width", RuleKind::TrackWidth),
            COL_CLEARANCE => ("clearance", RuleKind::Clearance),
            COL_LENGTH_MIN | COL_LENGTH_MAX => ("length", RuleKind::Length),
            COL_PAIR_GAP => ("diff_pair_gap", RuleKind::DiffPairGap),
            _ => return,
        };

        if clearing {
            let values = match col {
                COL_LENGTH_MIN => {
                    let (_, existing_max) =
                        explicit_length_limits(&rs, self.active_tab, row_name, board);
                    existing_max.map(|max_nm| format!("max={}", max_nm as f64 / 1_000_000.0))
                }
                COL_LENGTH_MAX => {
                    let (existing_min, _) =
                        explicit_length_limits(&rs, self.active_tab, row_name, board);
                    existing_min.map(|min_nm| format!("min={}", min_nm as f64 / 1_000_000.0))
                }
                _ => None,
            };
            let updates = [ScopedRuleUpdate {
                kind_str,
                rule_kind,
                values,
            }];
            if let Some(rx) =
                apply_scoped_rule_updates(state, &rs, self.active_tab, row_name, &updates)
            {
                self.pending_batches.borrow_mut().push(rx);
            }
            return;
        }

        let values = match col {
            COL_WIDTH => {
                let Some(mm) = parse_length_mm(trimmed, unit) else {
                    return;
                };
                format!("min={mm} opt={mm}")
            }
            COL_CLEARANCE => {
                let Some(mm) = parse_length_mm(trimmed, unit) else {
                    return;
                };
                format!("min={mm}")
            }
            COL_LENGTH_MIN => {
                let Some(mm) = parse_length_mm(trimmed, unit) else {
                    return;
                };
                let (_, existing_max) = explicit_length_limits(&rs, self.active_tab, row_name, board);
                match existing_max {
                    Some(max_nm) => format!("min={mm} max={}", max_nm as f64 / 1_000_000.0),
                    None => format!("min={mm}"),
                }
            }
            COL_LENGTH_MAX => {
                let Some(mm) = parse_length_mm(trimmed, unit) else {
                    return;
                };
                let (existing_min, _) = explicit_length_limits(&rs, self.active_tab, row_name, board);
                match existing_min {
                    Some(min_nm) => format!("min={} max={mm}", min_nm as f64 / 1_000_000.0),
                    None => format!("max={mm}"),
                }
            }
            COL_PAIR_GAP => {
                let Some(mm) = parse_length_mm(trimmed, unit) else {
                    return;
                };
                format!("min={mm} opt={mm}")
            }
            _ => return,
        };

        let updates = [ScopedRuleUpdate {
            kind_str,
            rule_kind,
            values: Some(values),
        }];
        if let Some(rx) =
            apply_scoped_rule_updates(state, &rs, self.active_tab, row_name, &updates)
        {
            self.pending_batches.borrow_mut().push(rx);
        }
    }

    fn poll_pending_batches(&self, ctx: &egui::Context, state: &mut ShellState) {
        let mut batches = self.pending_batches.borrow_mut();
        if batches.is_empty() {
            return;
        }
        let mut remaining = Vec::with_capacity(batches.len());
        for rx in batches.drain(..) {
            match rx.try_recv() {
                Ok(reply) => {
                    if reply.is_error {
                        state.status.set_transient(reply.text.clone());
                    }
                    if !reply.text.is_empty() {
                        state.log.push(reply.text);
                    }
                }
                Err(TryRecvError::Empty) => {
                    remaining.push(rx);
                    ctx.request_repaint();
                }
                Err(TryRecvError::Disconnected) => {
                    state.status.set_transient(tr!(
                        "constraints-batch-disconnected",
                        context: "Error shown when a constraint update batch channel disconnects"
                    ));
                }
            }
        }
        *batches = remaining;
    }
}

impl Panel for ConstraintsPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!("panel-constraints-title", context: "Title of the Constraints panel")
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        self.poll_pending_batches(ui.ctx(), state);
        let tokens = state.ui_tokens.clone();

        let Some(snapshot) = state.snapshot.as_ref().map(Arc::clone) else {
            let msg = tr!(
                "panel-constraints-no-board",
                context: "Placeholder when no board is open in Constraints panel"
            );
            Self::draw_placeholder(ui, &tokens, &msg);
            return;
        };

        ui.horizontal(|ui| {
            for tab in ConstraintTab::ALL {
                let label = Self::tab_label(tab);
                if ui.selectable_label(self.active_tab == tab, &label).clicked() {
                    self.set_active_tab(tab);
                }
            }
        });
        ui.separator();

        let unit = Self::active_unit(state);
        let key = ConstraintsKey {
            snapshot_rev: snapshot.rev,
            board_ptr: Arc::as_ptr(&snapshot.board) as usize,
            rules_hash: hash_rules(&snapshot.board),
            tab: self.active_tab,
            unit,
            locale: crate::i18n::locale(),
            measured_rev: self.measured_rev,
        };

        if self.cached_key.as_ref() != Some(&key) {
            self.model_version += 1;
            let worker = self.worker.get_or_insert_with(ConstraintsWorker::new);
            let req_gen = worker.submit(
                Arc::clone(&snapshot),
                self.active_tab,
                unit,
                self.measured.clone(),
                self.model_version,
                ui.ctx().clone(),
            );
            self.cached_key = Some(key);
            self.pending_gen = Some(req_gen);
        }

        if let (Some(worker), Some(expected)) = (&self.worker, self.pending_gen)
            && let Some(computed) = worker.poll(expected)
        {
            self.computed = Some(computed);
            self.pending_gen = None;
        }

        let Some(computed) = self.computed.as_ref() else {
            let msg = tr!(
                "constraints-panel-loading",
                context: "Status text while constraints table is computing"
            );
            Self::draw_placeholder(ui, &tokens, &msg);
            return;
        };

        let model = Arc::clone(&computed.model);
        let out = ItemTable::show(
            ui,
            &tokens,
            &model,
            &mut self.table_state,
            &self.table_selection,
        );
        if let Some(next_sel) = out.selection_change {
            self.table_selection = next_sel;
        }
        if let Some(edit) = out.edited_cell {
            let raw = match &edit.value {
                CellValue::Text(s) => s.clone(),
                CellValue::Number { display, .. } => display.clone(),
                CellValue::Bool(b) => b.to_string(),
                CellValue::Marked { text, .. } => text.clone(),
            };
            self.dispatch_cell_edit(state, edit.row_id, edit.col, &raw);
        }
    }
}
