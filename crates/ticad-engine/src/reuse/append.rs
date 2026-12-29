//! Appending the layout of another board, and the net and layer remapping that it shares with
//! paste between boards (REQ_BRD_175, REQ_BRD_176, ARCH_PLACE_003, ARCH_EDIT_004).
//!
//! [`map_layers`] moves a source board's content onto the destination's layers and [`remap_nets`]
//! says what each of its nets becomes. Neither touches the destination or the source file.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;
use std::sync::Arc;

use ticad_model::area::RuleArea;
use ticad_model::board::{Board, GraphicGeom, NetId, PadKind};
use ticad_model::footprint::Footprint;
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::padstack::{BackDrillStop, Padstack, PadstackMode};
use ticad_model::stack::LayerStack;
use ticad_model::units::Point;

use crate::clipboard_paste::{insert_board, Insert, RefMode};
use crate::{Engine, EngineError};

/// What a net becomes when it is found neither by name nor through a component.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rest {
    /// A new net of the same name.
    Keep,
    /// A new net with this prefix before its name.
    Prefix(String),
    /// No net.
    NoNet,
}

/// The `nets=` option of `reuse.append` and `edit.paste`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetOption {
    /// The net of the same name, else the net that a component of the same reference and
    /// footprint has on the same pads, else a new net of the same name.
    Keep,
    /// Every item loses its net.
    Reset,
    /// Every net becomes a new net with this prefix; none is merged.
    Prefix(String),
    /// Pairs chosen by hand (an empty destination is no net); other nets are found as with
    /// [`NetOption::Keep`], with `rest` for those not found.
    Map { pairs: BTreeMap<String, String>, rest: Rest },
}

impl NetOption {
    /// `keep`, `reset`, `prefix:P` or `map:SRC=DST,...`, where `*=keep`, `*=none` or
    /// `*=prefix:P` in a map says what becomes of the nets that are not found.
    pub fn parse(text: &str) -> Result<NetOption, EngineError> {
        let text = text.trim();
        let bad = || {
            EngineError(format!("nets: expected 'keep', 'reset', 'prefix:P' or 'map:SRC=DST,...', got '{text}'"))
        };
        let prefix = |s: &str| s.strip_prefix("prefix:").filter(|p| !p.is_empty()).map(str::to_owned);
        match text {
            "keep" => return Ok(NetOption::Keep),
            "reset" => return Ok(NetOption::Reset),
            _ => {}
        }
        if let Some(p) = prefix(text) {
            return Ok(NetOption::Prefix(p));
        }
        let list = text.strip_prefix("map:").ok_or_else(bad)?;
        let mut pairs = BTreeMap::new();
        let mut rest = None;
        for item in list.split(',').map(str::trim).filter(|i| !i.is_empty()) {
            let (from, to) = item.split_once('=').map(|(a, b)| (a.trim(), b.trim())).ok_or_else(bad)?;
            let repeated = if from == "*" {
                let chosen = match to {
                    "keep" => Rest::Keep,
                    "none" => Rest::NoNet,
                    other => Rest::Prefix(prefix(other).ok_or_else(bad)?),
                };
                rest.replace(chosen).is_some()
            } else if from.is_empty() {
                return Err(bad());
            } else {
                pairs.insert(from.to_owned(), to.to_owned()).is_some()
            };
            if repeated {
                return Err(EngineError(format!("nets: '{from}' is mapped twice")));
            }
        }
        if pairs.is_empty() && rest.is_none() {
            return Err(bad());
        }
        Ok(NetOption::Map { pairs, rest: rest.unwrap_or(Rest::Keep) })
    }
}

/// What one source net becomes on the destination board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetTarget {
    NoNet,
    Existing(NetId),
    /// A net the destination does not have, or has with nothing on it.
    New(String),
}

/// The target of every source net.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetRemap {
    targets: Vec<NetTarget>,
    through: Vec<(String, String)>,
}

impl NetRemap {
    pub fn target(&self, source: NetId) -> &NetTarget {
        self.targets.get(source.0 as usize).unwrap_or(&NetTarget::NoNet)
    }

    /// The `(source, destination)` names found through a component: nets that change their name.
    pub fn through_components(&self) -> &[(String, String)] {
        &self.through
    }
}

/// The nets that something on `b` is connected to.
fn nets_in_use(b: &Board) -> HashSet<NetId> {
    let mut used = HashSet::new();
    for f in &b.footprints {
        used.extend(f.pads.iter().map(|p| p.net));
        used.extend(f.graphics.iter().map(|g| g.net));
        used.extend(f.zones.iter().map(|z| z.net));
    }
    used.extend(b.tracks.iter().map(|t| t.net));
    used.extend(b.vias.iter().map(|v| v.net));
    used.extend(b.zones.iter().map(|z| z.net));
    used.extend(b.graphics.iter().map(|g| g.net));
    used
}

/// `wanted`, or with the first suffix `_2`, `_3`, ... that no net in `used` and no name in `issued`
/// has. `used` holds the destination nets that have something on them or are some source net's
/// target.
fn free_name(dst: &Board, used: &HashSet<NetId>, issued: &mut BTreeSet<String>, wanted: String) -> String {
    let taken = |name: &str, issued: &BTreeSet<String>| {
        issued.contains(name) || dst.net(name).is_some_and(|id| used.contains(&id))
    };
    let mut name = wanted.clone();
    let mut n = 2usize;
    while taken(&name, issued) {
        name = format!("{wanted}_{n}");
        n += 1;
    }
    issued.insert(name.clone());
    name
}

fn pad_numbers(f: &Footprint) -> Vec<&str> {
    let mut numbers: Vec<&str> = f.pads.iter().map(|p| p.number.as_str()).collect();
    numbers.sort_unstable();
    numbers
}

/// The destination net of each source net in `open`, read from the pads of components that both
/// boards have (the same reference and footprint). A net is paired only when its pads agree on one
/// destination net that no other source net has, so two nets are never joined.
fn through_components(src: &Board, dst: &Board, open: &BTreeSet<NetId>, taken: &HashSet<NetId>) -> Vec<(NetId, NetId)> {
    let mut found: BTreeMap<NetId, BTreeSet<NetId>> = BTreeMap::new();
    for f in src.footprints.iter().filter(|f| !f.reference.is_empty()) {
        let mut twins = dst.footprints.iter().filter(|d| {
            d.reference == f.reference && d.lib_id == f.lib_id && pad_numbers(d) == pad_numbers(f)
        });
        let (Some(twin), None) = (twins.next(), twins.next()) else { continue };
        // KiCad's names for unconnected pads say nothing about which nets correspond.
        let connected = |b: &Board, n: NetId| n != NetId::NONE && !b.net_name(n).starts_with("unconnected-");
        for p in f.pads.iter().filter(|p| !p.number.is_empty() && open.contains(&p.net) && connected(src, p.net)) {
            let same = twin.pads.iter().filter(|q| q.number == p.number && connected(dst, q.net));
            found.entry(p.net).or_default().extend(same.map(|q| q.net));
        }
    }
    let single: Vec<(NetId, NetId)> = found
        .into_iter()
        .filter_map(|(s, to)| to.first().copied().filter(|_| to.len() == 1).map(|d| (s, d)))
        .collect();
    let mut claims: BTreeMap<NetId, usize> = BTreeMap::new();
    for &(_, d) in &single {
        *claims.entry(d).or_default() += 1;
    }
    single.into_iter().filter(|(_, d)| claims[d] == 1 && !taken.contains(d)).collect()
}

/// What every net of `src` becomes on `dst` under `option`. A pure function of its arguments.
pub fn remap_nets(src: &Board, dst: &Board, option: &NetOption) -> Result<NetRemap, EngineError> {
    let mut used = nets_in_use(dst);
    let mut issued = BTreeSet::new();
    let mut targets = vec![NetTarget::NoNet; src.nets.len()];
    let mut through = Vec::new();
    let named = || (0..src.nets.len() as u32).map(NetId).filter(|&n| !src.net_name(n).is_empty());
    let (pairs, rest) = match option {
        NetOption::Reset => return Ok(NetRemap { targets, through }),
        NetOption::Prefix(prefix) => {
            for n in named() {
                let wanted = format!("{prefix}{}", src.net_name(n));
                targets[n.0 as usize] = NetTarget::New(free_name(dst, &used, &mut issued, wanted));
            }
            return Ok(NetRemap { targets, through });
        }
        NetOption::Keep => (None, &Rest::Keep),
        NetOption::Map { pairs, rest } => (Some(pairs), rest),
    };

    if let Some(unknown) = pairs.into_iter().flatten().map(|(from, _)| from).find(|from| src.net(from).is_none()) {
        return Err(EngineError(format!("nets: the source has no net '{unknown}'")));
    }
    let mut open = BTreeSet::new();
    let mut taken = HashSet::new();
    for n in named() {
        let name = src.net_name(n);
        let target = match pairs.and_then(|p| p.get(name)) {
            Some(to) if to.is_empty() => NetTarget::NoNet,
            Some(to) => dst.net(to).map_or_else(|| NetTarget::New(to.clone()), NetTarget::Existing),
            None => match dst.net(name) {
                Some(id) => NetTarget::Existing(id),
                None => {
                    open.insert(n);
                    continue;
                }
            },
        };
        match &target {
            NetTarget::Existing(id) => {
                taken.insert(*id);
            }
            NetTarget::New(name) => {
                issued.insert(name.clone());
            }
            NetTarget::NoNet => {}
        }
        targets[n.0 as usize] = target;
    }
    for (s, d) in through_components(src, dst, &open, &taken) {
        open.remove(&s);
        targets[s.0 as usize] = NetTarget::Existing(d);
        through.push((src.net_name(s).to_owned(), dst.net_name(d).to_owned()));
    }
    // A declared net with nothing on it that a source net goes to is no longer free: a prefixed
    // name must not land on it. (A net taken through a component has a pad, so it is in use.)
    used.extend(taken);
    for n in open {
        let name = src.net_name(n);
        targets[n.0 as usize] = match rest {
            Rest::Keep => NetTarget::New(name.to_owned()),
            Rest::Prefix(prefix) => {
                NetTarget::New(free_name(dst, &used, &mut issued, format!("{prefix}{name}")))
            }
            Rest::NoNet => NetTarget::NoNet,
        };
    }
    Ok(NetRemap { targets, through })
}

/// `User.N`: a layer a board has only when it declares it. The other technical layers are on
/// every board.
fn is_user_layer(l: LayerId) -> bool {
    !l.is_copper() && l.0 >= LayerId::user(1).0
}

/// Copper layers in stack order; a board that declares none has the two outer ones.
fn copper_of(b: &Board) -> Vec<LayerId> {
    if b.copper_layers().is_empty() {
        vec![LayerId::F_CU, LayerId::B_CU]
    } else {
        b.copper_stack()
    }
}

/// The layer correspondence and the content it has no layer for.
struct Layers {
    table: BTreeMap<LayerId, Option<LayerId>>,
    dst_copper: Vec<LayerId>,
    dst_user: BTreeSet<LayerId>,
    src_copper: LayerSet,
    names: BTreeMap<LayerId, String>,
    missed: BTreeMap<LayerId, usize>,
}

impl Layers {
    /// Source layers are paired with destination layers by name, then by function: inner copper
    /// planes with planes and signal layers with signal layers in stack order, and user layers
    /// with the user layer of the same function. No two layers share a destination.
    fn new(src: &Board, dst: &Board) -> Layers {
        let dst_copper = copper_of(dst);
        let dst_user: BTreeSet<LayerId> = dst.layers.iter().map(|d| d.id).filter(|&l| is_user_layer(l)).collect();
        let mut table = BTreeMap::new();
        for outer in [LayerId::F_CU, LayerId::B_CU] {
            table.insert(outer, Some(outer));
        }
        let inner = |l: LayerId| l.is_copper() && l != LayerId::F_CU && l != LayerId::B_CU;
        let paired = |l: LayerId| inner(l) || is_user_layer(l);
        let targets: Vec<LayerId> = dst_copper.iter().copied().filter(|&l| inner(l)).chain(dst_user.clone()).collect();
        let def = |b: &Board, l: LayerId| b.layers.iter().find(|d| d.id == l).cloned();
        let name = |b: &Board, l: LayerId| def(b, l).map_or_else(|| l.name(), |d| d.name());
        let role = |b: &Board, l: LayerId| {
            let d = def(b, l);
            if l.is_copper() {
                Some(if d.is_some_and(|d| d.kind == "power") { "power" } else { "signal" }.to_owned())
            } else {
                d.and_then(|d| d.function)
            }
        };
        let sources: Vec<LayerId> = copper_of(src)
            .into_iter()
            .chain(src.layers.iter().map(|d| d.id).filter(|&l| is_user_layer(l)))
            .filter(|&l| paired(l))
            .collect();
        let mut taken = BTreeSet::new();
        for by_function in [false, true] {
            for &s in &sources {
                if table.contains_key(&s) {
                    continue;
                }
                let hit = targets.iter().copied().find(|&d| {
                    !taken.contains(&d)
                        && d.is_copper() == s.is_copper()
                        && if by_function {
                            role(src, s).is_some_and(|r| role(dst, d) == Some(r))
                        } else {
                            name(src, s) == name(dst, d)
                        }
                });
                if let Some(d) = hit {
                    taken.insert(d);
                    table.insert(s, Some(d));
                }
            }
        }
        for &s in &sources {
            table.entry(s).or_insert(None);
        }
        let names = src
            .layers
            .iter()
            .map(|d| {
                let (shown, canon) = (d.name(), d.id.name());
                (d.id, if shown == canon { canon } else { format!("{shown} ({canon})") })
            })
            .collect();
        let src_copper = copper_of(src).into_iter().fold(LayerSet::EMPTY, |s, l| s.union(LayerSet::single(l)));
        Layers { table, dst_copper, dst_user, src_copper, names, missed: BTreeMap::new() }
    }

    /// The destination of `l`. A layer the source does not declare keeps its identity.
    fn get(&self, l: LayerId) -> Option<LayerId> {
        match self.table.get(&l) {
            Some(to) => *to,
            None if l.is_copper() => Some(l).filter(|l| self.dst_copper.contains(l)),
            None if is_user_layer(l) => Some(l).filter(|l| self.dst_user.contains(l)),
            None => Some(l),
        }
    }

    /// [`Layers::get`], recording content that has no destination.
    fn one(&mut self, l: LayerId) -> Option<LayerId> {
        let to = self.get(l);
        if to.is_none() {
            *self.missed.entry(l).or_default() += 1;
        }
        to
    }

    /// Whether `set` is on every copper layer of the source.
    fn every_copper(&self, set: LayerSet) -> bool {
        set.copper().intersect(self.src_copper) == self.src_copper
    }

    /// The destinations of `set`. With `all_copper`, the copper part is instead every copper
    /// layer of the destination.
    fn set(&mut self, set: LayerSet, all_copper: bool) -> LayerSet {
        let mut out = LayerSet::EMPTY;
        for l in set.iter() {
            if all_copper && l.is_copper() {
                continue;
            }
            if let Some(to) = self.one(l) {
                out.insert(to);
            }
        }
        if all_copper {
            for &l in &self.dst_copper {
                out.insert(l);
            }
        }
        out
    }

    fn padstack(&mut self, stack: &mut Padstack, src: &LayerStack, dst: &LayerStack) {
        // The keys of a front, inner and back stack name its three shapes, not layers: the inner
        // one is `In1.Cu` whatever inner layers either board has.
        if stack.mode != PadstackMode::FrontInnerBack {
            stack.layers = std::mem::take(&mut stack.layers)
                .into_iter()
                .filter_map(|(l, shape)| self.one(l).map(|to| (to, shape)))
                .collect();
        }
        stack.extra = std::mem::take(&mut stack.extra)
            .into_iter()
            .filter_map(|(l, shape)| self.one(l).map(|to| (to, shape)))
            .collect();
        for cut in [&mut stack.back_drill.top, &mut stack.back_drill.bottom] {
            let Some(c) = cut else { continue };
            let BackDrillStop::Layer(uid) = c.stop else { continue };
            let to = src
                .layer_by_uid(uid)
                .and_then(|l| LayerId::from_name(&l.name))
                .and_then(|l| self.one(l))
                .and_then(|l| dst.layers.iter().find(|d| d.name == l.name()));
            match to {
                Some(layer) => c.stop = BackDrillStop::Layer(layer.uid),
                None => *cut = None,
            }
        }
    }

    fn report(&self) -> String {
        let list: Vec<String> = self
            .missed
            .iter()
            .map(|(l, n)| format!("{}: {n}", self.names.get(l).cloned().unwrap_or_else(|| l.name())))
            .collect();
        list.join(", ")
    }
}

/// Puts a zone on the destination layers; false when it has none left.
fn relayer_zone(layers: &mut Layers, zone: &mut ticad_model::board::Zone) -> bool {
    if zone.layers.is_empty() {
        return true;
    }
    // A rule area on every copper layer stays on every copper layer; a pour keeps its layers.
    let all_copper = RuleArea::from_zone(zone).is_some() && layers.every_copper(zone.layers);
    zone.layers = layers.set(zone.layers, all_copper);
    if !zone.fills.is_empty() {
        zone.fills =
            Arc::new(zone.fills.iter().filter_map(|(l, ring)| layers.get(*l).map(|to| (to, ring.clone()))).collect());
    }
    !zone.layers.is_empty()
}

/// Moves the content of `src` to the layers of `dst`, leaving out what has no layer there.
/// Returns that content as `layer: count, ...`, empty when everything has a layer.
pub(crate) fn map_layers(src: &mut Board, dst: &Board) -> String {
    let mut layers = Layers::new(src, dst);
    let l = &mut layers;
    let stack = src.stack.clone();

    for f in src.footprints.iter_mut() {
        let fab = if f.layer == LayerId::B_CU { LayerId::B_FAB } else { LayerId::F_FAB };
        f.pads.retain_mut(|p| {
            if p.layers.is_empty() {
                return true;
            }
            let through = matches!(p.kind, PadKind::ThruHole | PadKind::NpThruHole);
            p.layers = l.set(p.layers, through && l.every_copper(p.layers));
            p.unused.zone_connections = l.set(p.unused.zone_connections, false);
            l.padstack(&mut p.padstack, &stack, &dst.stack);
            !p.layers.is_empty()
        });
        f.graphics.retain_mut(|g| {
            let Some(to) = l.one(g.layer) else { return false };
            g.layer = to;
            if let GraphicGeom::Text { item, .. } = &mut g.geom {
                item.layer = to;
            }
            true
        });
        f.zones.retain_mut(|z| relayer_zone(l, z));
        f.barcodes.retain_mut(|b| l.one(b.layer).map(|to| b.layer = to).is_some());
        for field in &mut f.fields {
            match l.get(field.layer) {
                Some(to) => field.layer = to,
                None => {
                    field.layer = fab;
                    field.visible = false;
                }
            }
        }
        f.private_layers = f.private_layers.iter().filter_map(|&p| l.get(p)).collect();
    }

    src.tracks.retain(|t| l.one(t.layer).is_some());
    for t in src.tracks.iter_mut() {
        t.layer = l.get(t.layer).unwrap_or(t.layer);
    }
    src.vias.retain(|v| {
        let (a, b) = (l.one(v.layers.0), l.one(v.layers.1));
        a.is_some() && b.is_some() && a != b
    });
    for v in src.vias.iter_mut() {
        if let (Some(a), Some(b)) = (l.get(v.layers.0), l.get(v.layers.1)) {
            let at = |x: LayerId| l.dst_copper.iter().position(|&c| c == x);
            v.layers = if at(a) <= at(b) { (a, b) } else { (b, a) };
        }
        v.unused.zone_connections = l.set(v.unused.zone_connections, false);
        l.padstack(&mut v.padstack, &stack, &dst.stack);
    }
    let mut gone = HashSet::new();
    for z in src.zones.iter_mut() {
        if !relayer_zone(l, z) {
            gone.insert(z.uuid.clone());
        }
    }
    src.zones.retain(|z| !gone.contains(&z.uuid));
    for cutouts in src.zone_cutouts.values_mut() {
        *cutouts = std::mem::take(cutouts)
            .into_iter()
            .filter_map(|(layer, ring): (LayerId, Vec<Point>)| l.get(layer).map(|to| (to, ring)))
            .collect();
    }

    macro_rules! relayer {
        ($($store:ident $($field:ident).+),*) => {$(
            src.$store.retain(|x| l.one(x.$($field).+).is_some());
            for x in src.$store.iter_mut() {
                x.$($field).+ = l.get(x.$($field).+).unwrap_or(x.$($field).+);
            }
        )*};
    }
    relayer!(graphics layer, texts layer, dimensions layer, leaders callout.layer, tables layer, barcodes layer);
    for g in src.graphics.iter_mut() {
        if let GraphicGeom::Text { item, .. } = &mut g.geom {
            item.layer = g.layer;
        }
    }
    layers.report()
}

/// Hides the user fields that are marked visible but that no text draws, as older files hold
/// them: written into a new footprint they would appear.
fn hide_undrawn_fields(b: &mut Board) {
    for f in b.footprints.iter_mut() {
        let drawn: Vec<(String, LayerId)> = f
            .graphics
            .iter()
            .filter_map(|g| match &g.geom {
                GraphicGeom::Text { item, .. } => Some((item.text.clone(), g.layer)),
                _ => None,
            })
            .collect();
        for field in f.fields.iter_mut().filter(|x| x.name != "Reference" && x.name != "Value") {
            field.visible &= drawn.iter().any(|(text, layer)| *text == field.text && *layer == field.layer);
        }
    }
}

/// What [`append`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Appended {
    /// Objects added, not counting the group that holds them.
    pub count: usize,
    pub text: String,
}

/// Adds the layout of the board at `path` to the open board as one group and one undo step, with
/// its bounding-box centre at `at` (its own coordinates without one). References are reset by the
/// paste rules, so they stay unique. The file is only read.
pub fn append(engine: &mut Engine, path: &Path, at: Option<Point>, nets: &NetOption) -> Result<Appended, EngineError> {
    engine.board()?;
    // A scheduler job, so a large board being read is listed with its title and can be cancelled.
    let job = {
        let path = path.to_path_buf();
        engine.jobs().spawn_titled(ticad_core::jobs::JobClass::Foreground, "reuse.append", "Reading board", move |ctx| {
            let out = ticad_model::read::load(&path);
            (ctx.cancelled(), out)
        })
    };
    let mut src = match job.recv() {
        Some(Ok((false, Ok((board, _))))) => board,
        Some(Ok((false, Err(e)))) => return Err(EngineError(format!("read {}: {e}", path.display()))),
        Some(Err(_)) => return Err(EngineError("reuse.append panicked".to_owned())),
        Some(Ok((true, _))) | None => return Err(EngineError("append cancelled".to_owned())),
    };
    hide_undrawn_fields(&mut src);
    let name = path.file_stem().map_or_else(|| "appended".to_owned(), |s| s.to_string_lossy().into_owned());
    let done = insert_board(engine, src, Insert { at, refs: RefMode::Reset, nets, group: Some(name) })?;
    let text = format!(
        "appended {} object(s) from {} as group '{}'{}",
        done.count,
        path.display(),
        done.group.as_deref().unwrap_or_default(),
        done.notes()
    );
    Ok(Appended { count: done.count, text })
}
