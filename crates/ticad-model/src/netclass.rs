//! Net class membership: explicit assignment and pattern assignment, several classes per net,
//! and the effective parameter values (REQ_RUL_028, REQ_RUL_029).
//!
//! Patterns follow KiCad's `netclass_patterns`: each is tried both as a wildcard and as a regular
//! expression, anchored to the whole net name, with no prefix. The regular expression engine
//! simulates the automaton state set, so match time is O(pattern x name) with no backtracking.

use crate::board::{glob_match, Board, NetClass};
use crate::units::Nm;
use crate::NetId;
use std::sync::Arc;

/// Compile a class's patterns as whole-name regular expressions (`None`: not a valid one).
/// Done once when the rules are built, so lookups during parallel work are read-only.
pub(crate) fn compile_patterns(pats: &[String]) -> Vec<Option<Arc<Regex>>> {
    pats.iter().map(|p| Regex::new_full(p).ok().map(Arc::new)).collect()
}

/// Is `name` matched by any of the class's patterns (wildcard or regular expression)?
fn class_matches(c: &NetClass, name: &str) -> bool {
    c.patterns.iter().enumerate().any(|(k, p)| {
        glob_match(p, name)
            || match c.regexes.get(k) {
                Some(r) => r.as_ref().is_some_and(|r| r.is_match(name)),
                None => pattern_matches(p, name), // patterns edited after the rules were built
            }
    })
}

/// Indices into `board.rules.netclasses` of the classes `net` belongs to, best first: by
/// priority (lower wins; unset ranks after set; ties by declaration order), Default last.
/// Always deterministic. Empty only when the board has no classes.
pub fn classes_of(b: &Board, net: &str) -> Vec<usize> {
    let cs = &b.rules.netclasses;
    let explicit = b.rules.net_to_class.get(net);
    let mut hit: Vec<usize> = (0..cs.len())
        .filter(|&i| cs[i].name == "Default" || explicit.is_some_and(|e| e.contains(&i)) || class_matches(&cs[i], net))
        .collect();
    hit.sort_by_key(|&i| (cs[i].name == "Default", cs[i].priority.unwrap_or(i64::MAX), i));
    hit
}

/// Does `pat` match the whole net name `name`? As in KiCad, every pattern is tried both as a
/// regular expression and as a wildcard (`*`, `?`), each anchored to the whole name; there is
/// no prefix. A pattern that is not a valid regular expression is still tried as a wildcard.
/// Compiles the expression on every call: board lookups use the classes' precompiled copies.
pub fn pattern_matches(pat: &str, name: &str) -> bool {
    glob_match(pat, name) || Regex::new_full(pat).is_ok_and(|r| r.is_match(name))
}

/// A net's effective parameters (see [`effective`]); `name` is the best class's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effective<'a> {
    pub name: &'a str,
    pub clearance: Nm,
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
/// it (a value of 0 is "not set" and falls through); the name is the best class's. Derived from [`classes_of`].
pub fn effective(b: &Board, net: NetId) -> Option<Effective<'_>> {
    let cs = &b.rules.netclasses;
    let order = classes_of(b, b.net_name(net));
    let first = |get: fn(&NetClass) -> Nm| order.iter().map(|&i| get(&cs[i])).find(|&v| v != 0).unwrap_or(0);
    Some(Effective {
        name: cs[*order.first()?].name.as_str(),
        clearance: first(|c| c.clearance),
        track_width: first(|c| c.track_width),
        via_diameter: first(|c| c.via_diameter),
        via_drill: first(|c| c.via_drill),
        microvia_diameter: first(|c| c.microvia_diameter),
        microvia_drill: first(|c| c.microvia_drill),
        diff_pair_width: first(|c| c.diff_pair_width),
        diff_pair_gap: first(|c| c.diff_pair_gap),
        diff_pair_via_gap: first(|c| c.diff_pair_via_gap),
    })
}

#[derive(Clone, Debug, PartialEq)]
enum Inst {
    Char(char),
    Any,
    Class(Vec<(char, char)>, bool),
    Split(usize, usize),
    Jmp(usize),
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
}

/// A small regular expression: literals, `.`, classes `[a-z]` `[^x]`, `\d \w \s` (and
/// uppercase negations), escapes, groups, `|`, `* + ?`, `{n}` `{n,}` `{n,m}`, `^`, `$`.
#[derive(Clone, Debug, PartialEq)]
pub struct Regex {
    prog: Vec<Inst>,
}

const MAX_PROG: usize = 5000;
/// Most `emit` calls one pattern may cost. Bounds compile time even when repeated atoms emit
/// no instructions (`(){1000}{1000}`), which `MAX_PROG` alone does not.
const MAX_WORK: usize = 100_000;
/// Deepest group nesting (and longest quantifier chain on one atom) the parser accepts.
const MAX_DEPTH: usize = 64;

impl Regex {
    pub fn new(src: &str) -> Result<Regex, String> {
        Self::build(src, false)
    }

    /// As [`Regex::new`], but a match must span the whole text.
    pub fn new_full(src: &str) -> Result<Regex, String> {
        Self::build(src, true)
    }

    fn build(src: &str, full: bool) -> Result<Regex, String> {
        let chars: Vec<char> = src.chars().collect();
        let mut p = Parser { s: &chars, i: 0, depth: 0 };
        let mut node = p.alt()?;
        if p.i < chars.len() {
            return Err("unbalanced )".into());
        }
        if full {
            node = Node::Cat(vec![Node::Start, node, Node::End]);
        }
        let mut prog = Vec::new();
        emit(&node, &mut prog, 0, &mut 0)?;
        prog.push(Inst::Match);
        Ok(Regex { prog })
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
                .filter(|&pc| match &self.prog[pc] {
                    Inst::Char(x) => *x == c,
                    Inst::Any => true,
                    Inst::Class(r, neg) => r.iter().any(|&(a, b)| a <= c && c <= b) != *neg,
                    _ => false,
                })
                .map(|pc| pc + 1)
                .collect();
        }
        false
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
    }
    Ok(())
}

struct Parser<'a> {
    s: &'a [char],
    i: usize,
    depth: usize,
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
                if self.s[self.i..].starts_with(&['?', ':']) {
                    self.i += 2;
                }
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
                n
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
}
