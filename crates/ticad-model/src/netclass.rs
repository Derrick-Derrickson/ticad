//! Net class membership: explicit assignment and pattern assignment, several classes per net,
//! and the effective parameter values (REQ_RUL_028, REQ_RUL_029).
//!
//! Patterns follow KiCad's `netclass_patterns`: each is tried both as a wildcard and as a regular
//! expression, anchored to the whole net name, with no prefix. The regular expression engine
//! simulates the automaton state set, so match time is O(pattern x name) with no backtracking.
//!
//! Membership and effective values of every board net are resolved once per state of the
//! rules and net list (`NetTable`), so the DRC and router lookups are an index.

use crate::board::{glob_match, Board, NetClass};
use crate::units::Nm;
use crate::NetId;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

/// Is `name` matched by any of the class's patterns (wildcard, or the compiled whole-name
/// regular expression at the same index; `None` there: not a valid expression)?
fn class_matches(c: &NetClass, regexes: &[Option<Regex>], name: &str) -> bool {
    c.patterns.iter().zip(regexes).any(|(p, r)| glob_match(p, name) || r.as_ref().is_some_and(|r| r.is_match(name)))
}

/// The classes `matches(i)` (plus explicit assignments and Default) put `name` in, best first.
fn order(b: &Board, name: &str, matches: impl Fn(usize) -> bool) -> Vec<usize> {
    let cs = b.rules.netclasses();
    let explicit = b.rules.net_to_class().get(name);
    let mut hit: Vec<usize> =
        (0..cs.len()).filter(|&i| cs[i].name == "Default" || explicit.is_some_and(|e| e.contains(&i)) || matches(i)).collect();
    hit.sort_by_key(|&i| (cs[i].name == "Default", cs[i].priority.unwrap_or(i64::MAX), i));
    hit
}

fn compile(c: &NetClass) -> Vec<Option<Regex>> {
    c.patterns.iter().map(|p| Regex::new_full(p).ok()).collect()
}

/// Indices into `board.rules.netclasses()` of the classes the net called `name` belongs to,
/// best first: by priority (lower wins; unset ranks after set; ties by declaration order),
/// Default last. Always deterministic. Empty only when the board has no classes.
/// Works for any name (not only the board's nets) and compiles the patterns on every call;
/// for a board net, [`classes_of_net`] reads the per-net table instead.
pub fn classes_of(b: &Board, name: &str) -> Vec<usize> {
    let compiled: Vec<Vec<Option<Regex>>> = b.rules.netclasses().iter().map(compile).collect();
    order(b, name, |i| class_matches(&b.rules.netclasses()[i], &compiled[i], name))
}

/// [`classes_of`] for a board net, from the per-net table.
pub fn classes_of_net(b: &Board, net: NetId) -> Vec<usize> {
    with_entry(b, net, |e| e.order.clone())
}

/// The best class of a board net (see [`classes_of`]), from the per-net table.
pub fn best_class(b: &Board, net: NetId) -> Option<usize> {
    with_entry(b, net, |e| e.order.first().copied())
}

/// Does `pat` match the whole net name `name`? As in KiCad, every pattern is tried both as a
/// regular expression and as a wildcard (`*`, `?`), each anchored to the whole name; there is
/// no prefix. A pattern that is not a valid regular expression is still tried as a wildcard.
/// Compiles the expression on every call: board lookups use the per-net table.
pub fn pattern_matches(pat: &str, name: &str) -> bool {
    glob_match(pat, name) || Regex::new_full(pat).is_ok_and(|r| r.is_match(name))
}

/// A net's effective parameters (see [`effective`]); `name` is the best class's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effective<'a> {
    pub name: &'a str,
    pub clearance: Nm,
    /// True when a non-Default class of the net sets its own clearance (the Default class's is
    /// the board default).
    pub clearance_set: bool,
    pub track_width: Nm,
    pub via_diameter: Nm,
    pub via_drill: Nm,
    pub microvia_diameter: Nm,
    pub microvia_drill: Nm,
    pub diff_pair_width: Nm,
    pub diff_pair_gap: Nm,
    pub diff_pair_via_gap: Nm,
}

/// The class a net actually gets: for every parameter the value of the best class that sets
/// it (0 when none does); the name is the best class's. O(1): read from the per-net table.
pub fn effective(b: &Board, net: NetId) -> Option<Effective<'_>> {
    let (best, v, clearance_set) = with_entry(b, net, |e| {
        let cs = b.rules.netclasses();
        (e.order.first().copied(), e.values, e.order.iter().any(|&i| cs[i].name != "Default" && cs[i].clearance.is_some()))
    });
    let best = best?;
    Some(Effective {
        name: b.rules.netclasses()[best].name.as_str(),
        clearance: v[0],
        clearance_set,
        track_width: v[1],
        via_diameter: v[2],
        via_drill: v[3],
        microvia_diameter: v[4],
        microvia_drill: v[5],
        diff_pair_width: v[6],
        diff_pair_gap: v[7],
        diff_pair_via_gap: v[8],
    })
}

/// One distinct class membership: the class order and the effective values it gives.
#[derive(Debug)]
struct Entry {
    order: Vec<usize>,
    /// clearance, track width, via diameter and drill, microvia diameter and drill, diff
    /// pair width, gap and via gap.
    values: [Nm; 9],
}

impl Entry {
    fn new(cs: &[NetClass], order: Vec<usize>) -> Entry {
        let first = |get: fn(&NetClass) -> Option<Nm>| order.iter().find_map(|&i| get(&cs[i])).unwrap_or(0);
        let values = [
            first(|c| c.clearance),
            first(|c| c.track_width),
            first(|c| c.via_diameter),
            first(|c| c.via_drill),
            first(|c| c.microvia_diameter),
            first(|c| c.microvia_drill),
            first(|c| c.diff_pair_width),
            first(|c| c.diff_pair_gap),
            first(|c| c.diff_pair_via_gap),
        ];
        Entry { order, values }
    }
}

/// Class membership of every board net, resolved once per state of the rules and net list:
/// patterns are compiled and matched here, so lookups are an index.
#[derive(Debug)]
pub(crate) struct NetTable {
    /// (rules generation, number of nets) the table was built for.
    stamp: (u64, usize),
    /// NetId -> index into `entries`.
    by_net: Vec<u32>,
    /// Distinct memberships (most boards have a handful).
    entries: Vec<Entry>,
}

impl NetTable {
    fn build(b: &Board, stamp: (u64, usize)) -> NetTable {
        let cs = b.rules.netclasses();
        let compiled: Vec<Vec<Option<Regex>>> = cs.iter().map(compile).collect();
        let mut ids: HashMap<Vec<usize>, u32> = HashMap::new();
        let mut entries = Vec::new();
        let by_net = b
            .nets
            .iter()
            .map(|name| {
                let o = order(b, name, |i| class_matches(&cs[i], &compiled[i], name));
                *ids.entry(o).or_insert_with_key(|o| {
                    entries.push(Entry::new(cs, o.clone()));
                    (entries.len() - 1) as u32
                })
            })
            .collect();
        NetTable { stamp, by_net, entries }
    }
}

/// The board's cached [`NetTable`]; rebuilt when the rules (`Rules::netclasses_mut`,
/// `net_to_class_mut`, or a whole new `Rules`) or the number of nets change.
#[derive(Default)]
pub(crate) struct TableCache(RwLock<Option<Arc<NetTable>>>);

impl Clone for TableCache {
    fn clone(&self) -> Self {
        TableCache(RwLock::new(self.0.read().unwrap_or_else(|e| e.into_inner()).clone()))
    }
}

impl std::fmt::Debug for TableCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TableCache")
    }
}

type CachedNetTable = ((u64, usize), Arc<NetTable>);

thread_local! {
    /// The table this thread last used, with its stamp. A lookup that finds its stamp here touches
    /// no shared state: the shared cache is a lock and a reference count, and a pair search that
    /// asks it once per pair from every worker spent most of its time moving that cache line
    /// between cores (T1.153).
    static LOCAL: std::cell::RefCell<Option<CachedNetTable>> = const { std::cell::RefCell::new(None) };
}

/// The current table of `b`, built first if needed (the shared cache, behind its lock).
fn shared_table(b: &Board, stamp: (u64, usize)) -> Option<Arc<NetTable>> {
    {
        let g = b.netclass_table.0.read().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = g.as_ref().filter(|t| t.stamp == stamp) {
            return Some(t.clone());
        }
    }
    let mut g = b.netclass_table.0.write().unwrap_or_else(|e| e.into_inner());
    if g.as_deref().is_none_or(|t| t.stamp != stamp) {
        *g = Some(Arc::new(NetTable::build(b, stamp)));
    }
    g.clone()
}

/// Run `f` on the net's entry of the (current) per-net table, building it first if needed.
/// A NetId outside the net list resolves as the unnamed net.
fn with_entry<T>(b: &Board, net: NetId, f: impl FnOnce(&Entry) -> T) -> T {
    fn pick(t: &NetTable, net: NetId) -> Option<&Entry> {
        t.by_net.get(net.0 as usize).or(t.by_net.first()).map(|&k| &t.entries[k as usize])
    }
    let stamp = (b.rules.generation.0, b.nets.len());
    // A hit reads the thread's own table in place (no clone of the reference count either).
    let mut f = Some(f);
    let hit = LOCAL.with(|c| {
        let g = c.borrow();
        let (s, t) = g.as_ref()?;
        let e = if *s == stamp { pick(t, net)? } else { return None };
        Some((f.take().expect("f runs once"))(e))
    });
    if let Some(v) = hit {
        return v;
    }
    let f = f.expect("f has not run");
    let table = shared_table(b, stamp);
    if let Some(t) = &table {
        LOCAL.with(|c| *c.borrow_mut() = Some((stamp, t.clone())));
    }
    match table.as_deref().and_then(|t| pick(t, net)) {
        Some(e) => f(e),
        // No nets at all (not even the unnamed one): resolve "" directly.
        None => f(&Entry::new(b.rules.netclasses(), classes_of(b, ""))),
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Inst {
    Char(char),
    Any,
    Class(Vec<(char, char)>, bool),
    Split(usize, usize),
    Jmp(usize),
    Save(usize),
    Start,
    End,
    Match,
}

#[derive(Clone, Debug)]
enum Node {
    Empty,
    Lit(char),
    Any,
    Class(Vec<(char, char)>, bool),
    Start,
    End,
    Cat(Vec<Node>),
    Alt(Vec<Node>),
    Rep(Box<Node>, u32, Option<u32>),
    Group(usize, Box<Node>),
}

/// Capture group spans `(start, end)` in `char` indices; index `0` is the whole match.
pub type Captures = [Option<(usize, usize)>; 10];

/// A small regular expression: literals, `.`, classes `[a-z]` `[^x]`, `\d \w \s` (and
/// uppercase negations), escapes, groups, `|`, `* + ?`, `{n}` `{n,}` `{n,m}`, `^`, `$`.
#[derive(Clone, Debug, PartialEq)]
pub struct Regex {
    prog: Vec<Inst>,
    ci: bool,
}

const MAX_PROG: usize = 5000;
/// Most `emit` calls one pattern may cost. Bounds compile time even when repeated atoms emit
/// no instructions (`(){1000}{1000}`), which `MAX_PROG` alone does not.
const MAX_WORK: usize = 100_000;
/// Deepest group nesting (and longest quantifier chain on one atom) the parser accepts.
const MAX_DEPTH: usize = 64;

impl Regex {
    pub fn new(src: &str) -> Result<Regex, String> {
        Self::build(src, false, false)
    }

    /// As [`Regex::new`], with configurable ASCII case-insensitivity.
    pub fn new_ci(src: &str, case_insensitive: bool) -> Result<Regex, String> {
        Self::build(src, false, case_insensitive)
    }

    /// As [`Regex::new`], but a match must span the whole text.
    pub fn new_full(src: &str) -> Result<Regex, String> {
        Self::build(src, true, false)
    }

    fn build(src: &str, full: bool, ci: bool) -> Result<Regex, String> {
        let chars: Vec<char> = src.chars().collect();
        let mut p = Parser { s: &chars, i: 0, depth: 0, next_group: 0 };
        let mut node = p.alt()?;
        if p.i < chars.len() {
            return Err("unbalanced )".into());
        }
        if full {
            node = Node::Cat(vec![Node::Start, node, Node::End]);
        }
        node = Node::Group(0, Box::new(node));
        let mut prog = Vec::new();
        emit(&node, &mut prog, 0, &mut 0)?;
        prog.push(Inst::Match);
        Ok(Regex { prog, ci })
    }

    fn char_matches(&self, pc: usize, c: char) -> bool {
        match &self.prog[pc] {
            Inst::Char(x) => {
                if self.ci {
                    x.eq_ignore_ascii_case(&c)
                } else {
                    *x == c
                }
            }
            Inst::Any => true,
            Inst::Class(r, neg) => {
                let hit = r.iter().any(|&(a, b)| {
                    if self.ci {
                        let lc = c.to_ascii_lowercase();
                        a.to_ascii_lowercase() <= lc && lc <= b.to_ascii_lowercase()
                    } else {
                        a <= c && c <= b
                    }
                });
                hit != *neg
            }
            _ => false,
        }
    }

    /// Search `text` for a match anywhere (`new`), or a match of the whole text (`new_full`).
    pub fn is_match(&self, text: &str) -> bool {
        let t: Vec<char> = text.chars().collect();
        let mut cur: Vec<usize> = Vec::new();
        let mut seen = vec![usize::MAX; self.prog.len()];
        for pos in 0..=t.len() {
            // A new attempt starts at every position; follow epsilon edges here.
            let mut stack: Vec<usize> = vec![0];
            stack.extend(cur.iter().rev());
            let mut live = Vec::new();
            while let Some(pc) = stack.pop() {
                if seen[pc] == pos {
                    continue;
                }
                seen[pc] = pos;
                match &self.prog[pc] {
                    Inst::Jmp(a) => stack.push(*a),
                    Inst::Split(a, b) => {
                        stack.push(*b);
                        stack.push(*a);
                    }
                    Inst::Save(_) => stack.push(pc + 1),
                    Inst::Start => {
                        if pos == 0 {
                            stack.push(pc + 1)
                        }
                    }
                    Inst::End => {
                        if pos == t.len() {
                            stack.push(pc + 1)
                        }
                    }
                    Inst::Match => return true,
                    _ => live.push(pc),
                }
            }
            if pos == t.len() {
                break;
            }
            let c = t[pos];
            cur = live
                .into_iter()
                .filter(|&pc| self.char_matches(pc, c))
                .map(|pc| pc + 1)
                .collect();
        }
        false
    }

    /// Find the leftmost-first match in `t` at or after `start_pos`, returning capture spans.
    pub fn find_at(&self, t: &[char], start_pos: usize) -> Option<Captures> {
        const SLOTS: usize = 20;
        let mut cur: Vec<(usize, [Option<usize>; SLOTS])> = Vec::new();
        let mut seen = vec![usize::MAX; self.prog.len()];
        let mut best: Option<[Option<usize>; SLOTS]> = None;

        for pos in start_pos..=t.len() {
            let mut stack: Vec<(usize, [Option<usize>; SLOTS])> = Vec::new();
            if best.is_none() {
                stack.push((0, [None; SLOTS]));
            }
            stack.extend(cur.into_iter().rev());
            let mut live = Vec::new();
            while let Some((pc, mut slots)) = stack.pop() {
                if seen[pc] == pos {
                    continue;
                }
                seen[pc] = pos;
                match &self.prog[pc] {
                    Inst::Jmp(a) => stack.push((*a, slots)),
                    Inst::Split(a, b) => {
                        stack.push((*b, slots));
                        stack.push((*a, slots));
                    }
                    Inst::Save(s) => {
                        slots[*s] = Some(pos);
                        stack.push((pc + 1, slots));
                    }
                    Inst::Start => {
                        if pos == 0 {
                            stack.push((pc + 1, slots));
                        }
                    }
                    Inst::End => {
                        if pos == t.len() {
                            stack.push((pc + 1, slots));
                        }
                    }
                    Inst::Match => {
                        best = Some(slots);
                        break;
                    }
                    _ => live.push((pc, slots)),
                }
            }
            if pos == t.len() || (live.is_empty() && best.is_some()) {
                break;
            }
            let c = t[pos];
            cur = live
                .into_iter()
                .filter(|(pc, _)| self.char_matches(*pc, c))
                .map(|(pc, slots)| (pc + 1, slots))
                .collect();
        }

        best.map(|slots| {
            let mut caps = [None; 10];
            for (g, cap) in caps.iter_mut().enumerate() {
                if let (Some(a), Some(b)) = (slots[g * 2], slots[g * 2 + 1]) {
                    *cap = Some((a, b));
                }
            }
            caps
        })
    }
}

fn emit(n: &Node, p: &mut Vec<Inst>, depth: usize, work: &mut usize) -> Result<(), String> {
    *work += 1;
    if *work > MAX_WORK || p.len() > MAX_PROG {
        return Err("pattern too large".into());
    }
    if depth > MAX_DEPTH * 4 {
        return Err("pattern nested too deeply".into());
    }
    match n {
        Node::Empty => {}
        Node::Lit(c) => p.push(Inst::Char(*c)),
        Node::Any => p.push(Inst::Any),
        Node::Class(r, neg) => p.push(Inst::Class(r.clone(), *neg)),
        Node::Start => p.push(Inst::Start),
        Node::End => p.push(Inst::End),
        Node::Cat(v) => {
            for x in v {
                emit(x, p, depth + 1, work)?;
            }
        }
        Node::Alt(v) => {
            let mut jumps = Vec::new();
            for (k, x) in v.iter().enumerate() {
                if k + 1 < v.len() {
                    let split = p.len();
                    p.push(Inst::Split(split + 1, 0));
                    emit(x, p, depth + 1, work)?;
                    jumps.push(p.len());
                    p.push(Inst::Jmp(0));
                    let here = p.len();
                    p[split] = Inst::Split(split + 1, here);
                } else {
                    emit(x, p, depth + 1, work)?;
                }
            }
            let end = p.len();
            for j in jumps {
                p[j] = Inst::Jmp(end);
            }
        }
        Node::Rep(x, min, max) => {
            for _ in 0..*min {
                emit(x, p, depth + 1, work)?;
            }
            match max {
                None => {
                    let split = p.len();
                    p.push(Inst::Split(split + 1, 0));
                    emit(x, p, depth + 1, work)?;
                    p.push(Inst::Jmp(split));
                    let end = p.len();
                    p[split] = Inst::Split(split + 1, end);
                }
                Some(m) => {
                    let mut splits = Vec::new();
                    for _ in *min..*m {
                        splits.push(p.len());
                        p.push(Inst::Split(0, 0));
                        emit(x, p, depth + 1, work)?;
                    }
                    let end = p.len();
                    for s in splits {
                        p[s] = Inst::Split(s + 1, end);
                    }
                }
            }
        }
        Node::Group(gid, inner) => {
            p.push(Inst::Save(gid * 2));
            emit(inner, p, depth + 1, work)?;
            p.push(Inst::Save(gid * 2 + 1));
        }
    }
    Ok(())
}

struct Parser<'a> {
    s: &'a [char],
    i: usize,
    depth: usize,
    next_group: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }
    fn alt(&mut self) -> Result<Node, String> {
        let mut alts = vec![self.cat()?];
        while self.peek() == Some('|') {
            self.i += 1;
            alts.push(self.cat()?);
        }
        Ok(if alts.len() == 1 { alts.pop().unwrap() } else { Node::Alt(alts) })
    }
    fn cat(&mut self) -> Result<Node, String> {
        let mut v = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            let atom = self.atom()?;
            v.push(self.quant(atom)?);
        }
        Ok(if v.is_empty() { Node::Empty } else { Node::Cat(v) })
    }
    fn quant(&mut self, mut a: Node) -> Result<Node, String> {
        for _ in 0..=MAX_DEPTH {
            let (min, max) = match self.peek() {
                Some('*') => (0, None),
                Some('+') => (1, None),
                Some('?') => (0, Some(1)),
                Some('{') => {
                    let close = self.s[self.i..].iter().position(|&c| c == '}').ok_or("unclosed {")?;
                    let body: String = self.s[self.i + 1..self.i + close].iter().collect();
                    let num = |t: &str| t.trim().parse::<u32>().map_err(|_| "bad repeat count".to_string());
                    let r = match body.split_once(',') {
                        None => (num(&body)?, Some(num(&body)?)),
                        Some((lo, "")) => (num(lo)?, None),
                        Some((lo, hi)) => (num(lo)?, Some(num(hi)?)),
                    };
                    if r.1.is_some_and(|h| h < r.0) || r.0.max(r.1.unwrap_or(0)) > 1000 {
                        return Err("bad repeat count".into());
                    }
                    self.i += close;
                    r
                }
                _ => return Ok(a),
            };
            self.i += 1;
            a = Node::Rep(Box::new(a), min, max);
        }
        Err("too many repeats on one item".into())
    }
    fn atom(&mut self) -> Result<Node, String> {
        let c = self.peek().ok_or("unexpected end")?;
        self.i += 1;
        Ok(match c {
            '(' => {
                let gid = if self.s[self.i..].starts_with(&['?', ':']) {
                    self.i += 2;
                    None
                } else {
                    self.next_group += 1;
                    (self.next_group <= 9).then_some(self.next_group)
                };
                self.depth += 1;
                if self.depth > MAX_DEPTH {
                    return Err("pattern nested too deeply".into());
                }
                let n = self.alt()?;
                self.depth -= 1;
                if self.peek() != Some(')') {
                    return Err("unclosed (".into());
                }
                self.i += 1;
                match gid {
                    Some(g) => Node::Group(g, Box::new(n)),
                    None => n,
                }
            }
            '.' => Node::Any,
            '^' => Node::Start,
            '$' => Node::End,
            '[' => self.class()?,
            '\\' => {
                let e = self.peek().ok_or("trailing backslash")?;
                self.i += 1;
                match shorthand(e) {
                    Some((r, neg)) => Node::Class(r, neg),
                    None => Node::Lit(match e {
                        'n' => '\n',
                        't' => '\t',
                        e => e,
                    }),
                }
            }
            '*' | '+' | '?' | '{' => return Err("nothing to repeat".into()),
            c => Node::Lit(c),
        })
    }
    fn class(&mut self) -> Result<Node, String> {
        let neg = self.peek() == Some('^');
        if neg {
            self.i += 1;
        }
        let mut r = Vec::new();
        let mut first = true;
        loop {
            let c = self.peek().ok_or("unclosed [")?;
            self.i += 1;
            if c == ']' && !first {
                break;
            }
            first = false;
            let lo = if c == '\\' {
                let e = self.peek().ok_or("unclosed [")?;
                self.i += 1;
                if let Some((rs, false)) = shorthand(e) {
                    r.extend(rs);
                    continue;
                }
                e
            } else {
                c
            };
            if self.peek() == Some('-') && self.s.get(self.i + 1).is_some_and(|&n| n != ']') {
                let hi = self.s[self.i + 1];
                self.i += 2;
                if hi < lo {
                    return Err("bad range".into());
                }
                r.push((lo, hi));
            } else {
                r.push((lo, lo));
            }
        }
        Ok(Node::Class(r, neg))
    }
}

fn shorthand(c: char) -> Option<(Vec<(char, char)>, bool)> {
    let (r, neg) = match c {
        'd' | 'D' => (vec![('0', '9')], c == 'D'),
        'w' | 'W' => (vec![('0', '9'), ('a', 'z'), ('A', 'Z'), ('_', '_')], c == 'W'),
        's' | 'S' => (vec![(' ', ' '), ('\t', '\r')], c == 'S'),
        _ => return None,
    };
    Some((r, neg))
}

#[cfg(test)]
mod tests {
    use super::Regex;
    #[test]
    fn basics() {
        let m = |re: &str, s: &str| Regex::new(re).unwrap().is_match(s);
        assert!(m("^D[0-9]{2}$", "D12"));
        assert!(!m("^D[0-9]{2}$", "D123"));
        assert!(m("(USB|HDMI)_[PN]$", "/HDMI_P"));
        assert!(!m("^a+$", "aab"));
        assert!(Regex::new("(a").is_err());
        assert!(Regex::new_full("D[0-9]+").unwrap().is_match("D12"));
        assert!(!Regex::new_full("D[0-9]+").unwrap().is_match("xD12"));
        assert!(Regex::new_full("a|b").unwrap().is_match("b"));
        assert!(!Regex::new_full("a|b").unwrap().is_match("ab"));
        assert!(Regex::new("a{,3}").is_err());
    }
    #[test]
    fn empty_repeats_are_bounded() {
        let t = std::time::Instant::now();
        assert!(Regex::new("(){1000}{1000}{1000}").is_err());
        assert!(Regex::new(&format!("(){}", "{1000}".repeat(64))).is_err());
        assert!(t.elapsed().as_secs() < 5);
        assert!(Regex::new("(){1000}x{1000}").is_ok());
    }
    #[test]
    fn nesting_is_bounded() {
        let deep = format!("{}a{}", "(".repeat(100_000), ")".repeat(100_000));
        assert!(Regex::new(&deep).is_err());
        assert!(Regex::new(&format!("a{}", "*".repeat(100_000))).is_err());
        assert!(Regex::new(&format!("{}a{}", "(".repeat(60), ")".repeat(60))).is_ok());
    }
    #[test]
    fn no_catastrophic_backtracking() {
        let r = Regex::new("^(a*)*(a|aa)*b$").unwrap();
        assert!(!r.is_match(&"a".repeat(5000)));
    }
    #[test]
    fn captures_and_case_insensitive() {
        let r = Regex::new("C([0-9]+)").unwrap();
        let t: Vec<char> = "xC42y".chars().collect();
        let caps = r.find_at(&t, 0).unwrap();
        assert_eq!(caps[0], Some((1, 4)));
        assert_eq!(caps[1], Some((2, 4)));

        let r_ci = Regex::new_ci("([a-z]+)", true).unwrap();
        let t2: Vec<char> = "12ABC34".chars().collect();
        let caps2 = r_ci.find_at(&t2, 0).unwrap();
        assert_eq!(caps2[0], Some((2, 5)));
        assert_eq!(caps2[1], Some((2, 5)));
    }
}
