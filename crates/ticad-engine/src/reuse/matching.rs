//! Component and net correspondence between two circuits.
//!
//! [`match_circuits`] pairs components first by schematic hierarchy path (the same path under
//! another sheet instance), then by footprint and connectivity. A pair is made only when it is
//! the one possibility for both its components; everything else is left for a manual mapping.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use ticad_model::board::{Board, NetId};
use ticad_model::footprint::Footprint;

/// One component, with what matching and checking need of it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Part {
    uuid: String,
    reference: String,
    lib_id: String,
    value: String,
    /// Symbol-path segments: sheet instances, then the symbol.
    path: Vec<String>,
    /// Pad number to the nets of the pads that carry it, sorted.
    pads: BTreeMap<String, Vec<NetId>>,
}

impl Part {
    fn new(f: &Footprint) -> Part {
        let mut pads: BTreeMap<String, Vec<NetId>> = BTreeMap::new();
        for p in &f.pads {
            pads.entry(p.number.clone()).or_default().push(p.net);
        }
        pads.values_mut().for_each(|v| v.sort_unstable());
        Part {
            uuid: f.uuid.clone(),
            reference: f.reference.clone(),
            lib_id: f.lib_id.clone(),
            value: f.value.clone(),
            path: f.symbol_path.split('/').filter(|s| !s.is_empty()).map(str::to_owned).collect(),
            pads,
        }
    }

    /// Same footprint: library ID and pad numbers.
    fn compatible(&self, o: &Part) -> bool {
        self.lib_id == o.lib_id
            && self.pads.len() == o.pads.len()
            && self.pads.iter().zip(&o.pads).all(|(a, b)| a.0 == b.0 && a.1.len() == b.1.len())
    }

    /// The nets of the two parts, pad by pad. Only for compatible parts.
    fn net_pairs<'a>(&'a self, o: &'a Part) -> impl Iterator<Item = (NetId, NetId)> + 'a {
        self.pads.values().zip(o.pads.values()).flat_map(|(a, b)| a.iter().copied().zip(b.iter().copied()))
    }
}

/// A source net and the target net that corresponds to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetPair {
    pub source_id: NetId,
    pub target_id: NetId,
    pub source: String,
    pub target: String,
    /// Either net also connects components outside its circuit (the source set, or the
    /// matched targets).
    pub boundary: bool,
}

/// A contradiction in a [`Mapping`], by component reference or net name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Conflict {
    /// Several source components map to one target.
    SharedTarget { target: String, sources: Vec<String> },
    /// The footprints (library ID or pad numbers) differ.
    Footprint { source: String, target: String },
    /// The pads of one source net are on several target nets.
    SplitNet { source: String, targets: Vec<String> },
    /// The pads of one target net come from several source nets.
    MergedNet { target: String, sources: Vec<String> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MappingError {
    /// The text is not a list of `source:target` pairs.
    Syntax(String),
    /// No component with this reference or UUID.
    UnknownComponent(String),
    /// Several components have this reference; name one by UUID.
    AmbiguousReference(String),
    NotInSource(String),
    NotACandidate(String),
    /// A source component is named twice in one text.
    Repeated(String),
    /// A `map=` group beyond the number of target sets.
    NoTargetSet(String),
}

impl fmt::Display for MappingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MappingError::Syntax(s) => write!(f, "'{s}' is not a source:target pair"),
            MappingError::UnknownComponent(s) => write!(f, "no component '{s}'"),
            MappingError::AmbiguousReference(s) => write!(f, "several components are named '{s}'"),
            MappingError::NotInSource(s) => write!(f, "'{s}' is not in the source set"),
            MappingError::NotACandidate(s) => write!(f, "'{s}' is not a target candidate"),
            MappingError::Repeated(s) => write!(f, "'{s}' is mapped twice"),
            MappingError::NoTargetSet(s) => write!(f, "there is no target set for '{s}'"),
        }
    }
}

impl std::error::Error for MappingError {}

/// The correspondence of a source circuit with target candidates. It holds what it needs of
/// the board it was made from, so it can be edited and checked without it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mapping {
    source: Vec<Part>,
    candidates: Vec<Part>,
    /// For each source part, the index of its target.
    targets: Vec<Option<usize>>,
    /// Each net of those parts: its name and the UUIDs of every component on it.
    nets: BTreeMap<NetId, (String, BTreeSet<String>)>,
}

/// `R2` before `R10`.
pub(super) fn natural(s: &str) -> Vec<(String, u64, usize)> {
    let mut out = Vec::new();
    let mut rest = s;
    while !rest.is_empty() {
        let text = rest.find(|c: char| c.is_ascii_digit()).unwrap_or(rest.len());
        let tail = &rest[text..];
        let digits = tail.find(|c: char| !c.is_ascii_digit()).unwrap_or(tail.len());
        out.push((rest[..text].to_owned(), tail[..digits].parse().unwrap_or(u64::MAX), digits));
        rest = &tail[digits..];
    }
    out
}

fn find(board: &Board, name: &str) -> Result<Part, MappingError> {
    if let Some(f) = board.footprints.iter().find(|f| f.uuid == name) {
        return Ok(Part::new(f));
    }
    let mut hits = board.footprints.iter().filter(|f| f.reference == name);
    match (hits.next(), hits.next()) {
        (Some(f), None) => Ok(Part::new(f)),
        (Some(_), Some(_)) => Err(MappingError::AmbiguousReference(name.to_owned())),
        _ => Err(MappingError::UnknownComponent(name.to_owned())),
    }
}

fn parts<S: AsRef<str>>(board: &Board, names: &[S]) -> Result<Vec<Part>, MappingError> {
    let mut out = names.iter().map(|n| find(board, n.as_ref())).collect::<Result<Vec<_>, _>>()?;
    out.sort_by_cached_key(|p| (natural(&p.reference), p.uuid.clone()));
    out.dedup_by(|a, b| a.uuid == b.uuid);
    Ok(out)
}

/// Matches the components `source` to components among `candidates` (both references or
/// UUIDs). Candidates that are also in the source set are ignored. The result depends only on
/// the board and the two sets, not on the order they are given in.
pub fn match_circuits<S: AsRef<str>, T: AsRef<str>>(
    board: &Board,
    source: &[S],
    candidates: &[T],
) -> Result<Mapping, MappingError> {
    let mut m = empty_mapping(board, source, candidates)?;
    m.match_hierarchy();
    m.match_connectivity();
    Ok(m)
}

/// The two sets of [`match_circuits`] with no component paired: for completing a mapping that a
/// command has already made, without matching again.
pub fn empty_mapping<S: AsRef<str>, T: AsRef<str>>(
    board: &Board,
    source: &[S],
    candidates: &[T],
) -> Result<Mapping, MappingError> {
    let source = parts(board, source)?;
    let in_source: BTreeSet<&str> = source.iter().map(|p| p.uuid.as_str()).collect();
    let mut candidates = parts(board, candidates)?;
    candidates.retain(|p| !in_source.contains(p.uuid.as_str()));

    let used: BTreeSet<NetId> = source
        .iter()
        .chain(&candidates)
        .flat_map(|p| p.pads.values().flatten().copied())
        .filter(|n| *n != NetId::NONE)
        .collect();
    let mut nets: BTreeMap<NetId, (String, BTreeSet<String>)> =
        used.into_iter().map(|n| (n, (board.net_name(n).to_owned(), BTreeSet::new()))).collect();
    for f in board.footprints.iter() {
        for p in &f.pads {
            if let Some((_, on)) = nets.get_mut(&p.net) {
                on.insert(f.uuid.clone());
            }
        }
    }

    let targets = vec![None; source.len()];
    Ok(Mapping { source, candidates, targets, nets })
}

/// The name of `p` in mapping text: its reference, or its UUID when `list` shares the reference.
fn name_in<'a>(list: &[Part], p: &'a Part) -> &'a str {
    let shared = list.iter().filter(|o| o.reference == p.reference).count() > 1;
    if shared { &p.uuid } else { &p.reference }
}

/// How many leading sheet instances all the source paths share.
fn common_sheets(source: &[Part]) -> Vec<String> {
    let mut sheets = source.iter().filter_map(|p| p.path.split_last().map(|(_, s)| s));
    let Some(first) = sheets.next() else { return Vec::new() };
    let len = sheets.fold(first.len(), |len, s| first.iter().zip(s).take(len).take_while(|(a, b)| a == b).count());
    first[..len].to_vec()
}

impl Mapping {
    /// Pairs components with the same path under one other sheet instance. Candidates that
    /// hold several instances give no pairs: choosing one would be a guess.
    fn match_hierarchy(&mut self) {
        let prefix = common_sheets(&self.source);
        let mut instances: BTreeMap<&[String], Vec<(usize, usize)>> = BTreeMap::new();
        for (s, part) in self.source.iter().enumerate() {
            let Some(relative) = part.path.get(prefix.len()..).filter(|r| !r.is_empty()) else { continue };
            for (t, c) in self.candidates.iter().enumerate() {
                if let Some(head) = c.path.strip_suffix(relative)
                    && head != prefix.as_slice()
                    && part.compatible(c)
                {
                    instances.entry(head).or_default().push((s, t));
                }
            }
        }
        if instances.len() != 1 {
            return;
        }
        for pairs in instances.into_values() {
            for &(s, t) in &pairs {
                // Duplicated paths (a footprint copied on the board) are left unmatched.
                if pairs.iter().filter(|p| p.0 == s || p.1 == t).count() == 1 {
                    self.targets[s] = Some(t);
                }
            }
        }
    }

    /// Grows the mapping from the pairs made so far. A round pairs every component whose one
    /// consistent candidate is consistent with no other component, unless two such pairs
    /// contradict each other. Footprint and connectivity decide; equal values are asked only when
    /// they leave nothing to pair. It reads no hierarchy data, so it is also the matching of a
    /// placement pattern copy.
    pub(super) fn match_connectivity(&mut self) {
        loop {
            let mut new = self.forced_pairs(false);
            if new.is_empty() {
                new = self.forced_pairs(true);
            }
            if new.is_empty() {
                return;
            }
            for (s, t) in new {
                self.targets[s] = Some(t);
            }
        }
    }

    fn forced_pairs(&self, by_value: bool) -> Vec<(usize, usize)> {
        let (forward, back) = self.net_maps();
        let used: BTreeSet<usize> = self.targets.iter().flatten().copied().collect();
        let consistent = |a: &Part, b: &Part| {
            let pairs: Vec<(NetId, NetId)> = a.net_pairs(b).collect();
            pairs.iter().all(|&(x, y)| {
                (x == NetId::NONE) == (y == NetId::NONE)
                    && forward.get(&x).is_none_or(|to| to.contains(&y))
                    && back.get(&y).is_none_or(|from| from.contains(&x))
                    // Pads joined inside one part are joined in the other.
                    && pairs.iter().all(|&(u, v)| (x == u) == (y == v))
            })
        };
        let mut candidates: Vec<(usize, Vec<usize>)> = Vec::new();
        let mut claims: BTreeMap<usize, usize> = BTreeMap::new();
        for (s, a) in self.source.iter().enumerate() {
            if self.targets[s].is_some() {
                continue;
            }
            let list: Vec<usize> = self
                .candidates
                .iter()
                .enumerate()
                .filter(|&(t, b)| {
                    !used.contains(&t) && a.compatible(b) && (!by_value || a.value == b.value) && consistent(a, b)
                })
                .map(|(t, _)| t)
                .collect();
            for &t in &list {
                *claims.entry(t).or_default() += 1;
            }
            candidates.push((s, list));
        }
        let forced: Vec<(usize, usize)> = candidates
            .into_iter()
            .filter_map(|(s, list)| match list[..] {
                [t] if claims[&t] == 1 => Some((s, t)),
                _ => None,
            })
            .collect();
        self.agreeing(&forced)
    }

    /// The pairs of one round that agree with each other on every net. All pairs of a
    /// disagreement are dropped: keeping any of them would be a choice between them.
    fn agreeing(&self, pairs: &[(usize, usize)]) -> Vec<(usize, usize)> {
        let of = |&(s, t): &(usize, usize)| {
            self.source[s].net_pairs(&self.candidates[t]).filter(|&(x, y)| x != NetId::NONE && y != NetId::NONE)
        };
        let mut forward: BTreeMap<NetId, BTreeSet<NetId>> = BTreeMap::new();
        let mut back: BTreeMap<NetId, BTreeSet<NetId>> = BTreeMap::new();
        for (x, y) in pairs.iter().flat_map(of) {
            forward.entry(x).or_default().insert(y);
            back.entry(y).or_default().insert(x);
        }
        pairs.iter().copied().filter(|p| of(p).all(|(x, y)| forward[&x].len() == 1 && back[&y].len() == 1)).collect()
    }

    /// The matched pairs of parts.
    fn matched(&self) -> impl Iterator<Item = (&Part, &Part)> {
        self.source.iter().zip(&self.targets).filter_map(|(s, t)| t.map(|t| (s, &self.candidates[t])))
    }

    /// Source net to target nets, and back, over the matched pads.
    #[allow(clippy::type_complexity)]
    fn net_maps(&self) -> (BTreeMap<NetId, BTreeSet<NetId>>, BTreeMap<NetId, BTreeSet<NetId>>) {
        let (mut forward, mut back) = (BTreeMap::new(), BTreeMap::new());
        for (a, b) in self.matched().filter(|(a, b)| a.compatible(b)) {
            for (x, y) in a.net_pairs(b) {
                if x != NetId::NONE && y != NetId::NONE {
                    forward.entry(x).or_insert_with(BTreeSet::new).insert(y);
                    back.entry(y).or_insert_with(BTreeSet::new).insert(x);
                }
            }
        }
        (forward, back)
    }

    fn name(&self, n: NetId) -> String {
        self.nets.get(&n).map(|(name, _)| name.clone()).unwrap_or_default()
    }

    fn names(&self, nets: &BTreeSet<NetId>) -> Vec<String> {
        let mut v: Vec<String> = nets.iter().map(|&n| self.name(n)).collect();
        v.sort_by_cached_key(|n| natural(n));
        v
    }

    /// The component pairs `(source, target)` by reference, in reference order of the source.
    pub fn pairs(&self) -> Vec<(&str, &str)> {
        self.matched().map(|(a, b)| (a.reference.as_str(), b.reference.as_str())).collect()
    }

    /// The component pairs `(source, target)` by footprint UUID.
    pub fn uuid_pairs(&self) -> Vec<(&str, &str)> {
        self.matched().map(|(a, b)| (a.uuid.as_str(), b.uuid.as_str())).collect()
    }

    /// Source components without a target.
    pub fn unmatched(&self) -> Vec<&str> {
        self.source.iter().zip(&self.targets).filter(|(_, t)| t.is_none()).map(|(s, _)| s.reference.as_str()).collect()
    }

    /// Candidates that no source component maps to.
    pub fn unused_candidates(&self) -> Vec<&str> {
        let used: BTreeSet<usize> = self.targets.iter().flatten().copied().collect();
        self.candidates.iter().enumerate().filter(|(t, _)| !used.contains(t)).map(|(_, p)| p.reference.as_str()).collect()
    }

    /// The net correspondence that the component pairs give, sorted by source net name.
    pub fn nets(&self) -> Vec<NetPair> {
        let sources: BTreeSet<&str> = self.source.iter().map(|p| p.uuid.as_str()).collect();
        let targets: BTreeSet<&str> = self.matched().map(|(_, b)| b.uuid.as_str()).collect();
        let outside = |n: NetId, set: &BTreeSet<&str>| {
            self.nets.get(&n).is_some_and(|(_, on)| on.iter().any(|u| !set.contains(u.as_str())))
        };
        let mut out: Vec<NetPair> = self
            .net_maps()
            .0
            .into_iter()
            .flat_map(|(x, to)| to.into_iter().map(move |y| (x, y)))
            .map(|(x, y)| NetPair {
                source_id: x,
                target_id: y,
                source: self.name(x),
                target: self.name(y),
                boundary: outside(x, &sources) || outside(y, &targets),
            })
            .collect();
        out.sort_by_cached_key(|p| (natural(&p.source), natural(&p.target), p.source_id, p.target_id));
        out
    }

    /// Nets of the source components that no matched pad gives a target.
    pub fn unmatched_nets(&self) -> Vec<String> {
        let mapped = self.net_maps().0;
        let open: BTreeSet<NetId> = self
            .source
            .iter()
            .flat_map(|p| p.pads.values().flatten().copied())
            .filter(|n| *n != NetId::NONE && !mapped.contains_key(n))
            .collect();
        self.names(&open)
    }

    /// Whether every source component has a target. It does not say that the mapping is
    /// free of [`conflicts`](Mapping::conflicts).
    pub fn is_complete(&self) -> bool {
        self.targets.iter().all(Option::is_some)
    }

    /// Shared targets, then differing footprints, then split and merged nets.
    pub fn conflicts(&self) -> Vec<Conflict> {
        let mut shared: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        for (s, t) in self.source.iter().zip(&self.targets) {
            if let Some(t) = t {
                shared.entry(*t).or_default().push(s.reference.clone());
            }
        }
        let mut out: Vec<Conflict> = shared
            .into_iter()
            .filter(|(_, sources)| sources.len() > 1)
            .map(|(t, sources)| Conflict::SharedTarget { target: self.candidates[t].reference.clone(), sources })
            .collect();
        out.extend(self.matched().filter(|(a, b)| !a.compatible(b)).map(|(a, b)| Conflict::Footprint {
            source: a.reference.clone(),
            target: b.reference.clone(),
        }));
        let (forward, back) = self.net_maps();
        out.extend(forward.iter().filter(|(_, to)| to.len() > 1).map(|(&x, to)| Conflict::SplitNet {
            source: self.name(x),
            targets: self.names(to),
        }));
        out.extend(back.iter().filter(|(_, from)| from.len() > 1).map(|(&y, from)| Conflict::MergedNet {
            target: self.name(y),
            sources: self.names(from),
        }));
        out
    }

    fn index(list: &[Part], name: &str) -> Result<Option<usize>, MappingError> {
        if let Some(i) = list.iter().position(|p| p.uuid == name) {
            return Ok(Some(i));
        }
        let mut hits = list.iter().enumerate().filter(|(_, p)| p.reference == name);
        match (hits.next(), hits.next()) {
            (Some(_), Some(_)) => Err(MappingError::AmbiguousReference(name.to_owned())),
            (hit, _) => Ok(hit.map(|(i, _)| i)),
        }
    }

    fn source_index(&self, name: &str) -> Result<usize, MappingError> {
        Self::index(&self.source, name)?.ok_or_else(|| MappingError::NotInSource(name.to_owned()))
    }

    fn candidate_index(&self, name: &str) -> Result<usize, MappingError> {
        Self::index(&self.candidates, name)?.ok_or_else(|| MappingError::NotACandidate(name.to_owned()))
    }

    /// Maps `source` to `target` by hand (references or UUIDs), replacing its earlier target.
    /// A choice that contradicts the rest is kept and listed by [`conflicts`](Mapping::conflicts).
    pub fn set(&mut self, source: &str, target: &str) -> Result<(), MappingError> {
        let (s, t) = (self.source_index(source)?, self.candidate_index(target)?);
        self.targets[s] = Some(t);
        Ok(())
    }

    /// Removes the target of `source`.
    pub fn unset(&mut self, source: &str) -> Result<(), MappingError> {
        let s = self.source_index(source)?;
        self.targets[s] = None;
        Ok(())
    }

    /// Applies `R1:R101,R2:R102,...` as [`set`](Mapping::set) does. On an error nothing changes.
    pub fn apply_text(&mut self, text: &str) -> Result<(), MappingError> {
        let mut changes: BTreeMap<usize, usize> = BTreeMap::new();
        for item in text.split(',').map(str::trim).filter(|i| !i.is_empty()) {
            let (a, b) = item
                .split_once(':')
                .map(|(a, b)| (a.trim(), b.trim()))
                .filter(|(a, b)| !a.is_empty() && !b.is_empty() && !b.contains(':'))
                .ok_or_else(|| MappingError::Syntax(item.to_owned()))?;
            if changes.insert(self.source_index(a)?, self.candidate_index(b)?).is_some() {
                return Err(MappingError::Repeated(a.to_owned()));
            }
        }
        for (s, t) in changes {
            self.targets[s] = Some(t);
        }
        Ok(())
    }

    /// The pairs in the form [`apply_text`](Mapping::apply_text) reads. A reference that several
    /// components share is written as the UUID.
    pub fn to_text(&self) -> String {
        let pairs: Vec<String> = self
            .matched()
            .map(|(a, b)| format!("{}:{}", name_in(&self.source, a), name_in(&self.candidates, b)))
            .collect();
        pairs.join(",")
    }

    /// The source components as [`to_text`](Mapping::to_text) names them, in reference order.
    pub fn source_names(&self) -> Vec<&str> {
        self.source.iter().map(|p| name_in(&self.source, p)).collect()
    }

    /// The target candidates as [`to_text`](Mapping::to_text) names them, in reference order.
    pub fn candidate_names(&self) -> Vec<&str> {
        self.candidates.iter().map(|p| name_in(&self.candidates, p)).collect()
    }

    /// The UUID of the source component `name` (a reference or UUID).
    pub fn source_uuid(&self, name: &str) -> Result<&str, MappingError> {
        Ok(&self.source[self.source_index(name)?].uuid)
    }

    /// The UUID of the target candidate `name` (a reference or UUID).
    pub fn candidate_uuid(&self, name: &str) -> Result<&str, MappingError> {
        Ok(&self.candidates[self.candidate_index(name)?].uuid)
    }

    /// The target of the source component `name`, as [`to_text`](Mapping::to_text) names it.
    pub fn target_of(&self, name: &str) -> Result<Option<&str>, MappingError> {
        let s = self.source_index(name)?;
        Ok(self.targets[s].map(|t| name_in(&self.candidates, &self.candidates[t])))
    }

    /// The candidates with the footprint of the source component `name` (library ID and pad
    /// numbers), taken or not.
    pub fn compatible_targets(&self, name: &str) -> Result<Vec<&str>, MappingError> {
        let part = &self.source[self.source_index(name)?];
        Ok(self.candidates.iter().filter(|c| part.compatible(c)).map(|c| name_in(&self.candidates, c)).collect())
    }
}
