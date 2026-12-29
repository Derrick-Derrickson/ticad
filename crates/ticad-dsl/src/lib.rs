//! **tl** — the ticad layout language. Terse, line-oriented, written by a model as plain text and
//! executed line by line *while it streams*.
//!
//! ```text
//! @U3.7 [LAYER] [wW]        begin a route at a pad          (LAYER: F.Cu B.Cu In1.Cu L1..Ln)
//! @X,Y LAYER [net NAME]     begin a route at a point
//! > X,Y                     segment to absolute mm
//! > +DX,+DY                 segment relative to the head (negative: > +-1,+-2 or > +0,-2)
//! > R<ANGLE                 segment relative to the head by distance and angle (e.g. > 5<45deg)
//! > @R12.1                  segment to a pad centre
//! v LAYER                   via, continue on LAYER
//! ?alt @A.1 @B.2 [N]        N auto-routed variants in parallel (image), then: pick K
//! u [N]                     undo N route steps
//! .                         commit the route
//! x                         abort the route
//! mv REF X,Y [rDEG]         place a footprint (absolute)
//! rot REF DEG               set rotation
//! del X,Y [LAYER|all]       delete tracks/vias under a point (asks for a layer if several)
//! rip NET                   rip up a net
//! netlist FILE [lib DIR]..  add missing footprints, set pad nets, check pins against pads
//! place TABLE.csv           place footprints from a table (ref,x,y[,rot][,side])
//! outline X0,Y0 X1,Y1 [rR] | outline poly X,Y X,Y ...   set the board outline
//! zone NET LAYERS [rect|poly] [key=value..]   add a copper zone (default: the board outline)
//! keepout LAYERS [rect|poly] [tracks=no vias=yes ..]  add a rule area
//! zoneset NAME|NET[@LAYER] key=value..   change zone settings (then refilled)    ?z  list zones
//! ?L [LAYER]                copper per layer (or per net on one layer)
//! ref REF X,Y [rDEG] | ref REF hide|show   move/hide a reference designator
//! refs auto [hide]          place references beside their parts (hide those with no room)
//! netclass NAME [clearance= width= via=D/d nets=P1,P2 also=P3]   create/change a netclass (.kicad_pro);
//!                           patterns are wildcards (* ?) or whole-name regular expressions;
//!                           nets= moves matching nets here, also= adds them (several classes)
//! fin [SECS] [norip] [on L1,L2]  auto-route every remaining connection, ripping up and
//!                           re-routing other nets where needed (default 120 s)
//! autolayers [F.Cu,B.Cu | all | default]   layers >>, ?alt and fin may put tracks on
//!                           (default: every layer not typed `power`)
//! ?v [X,Y WxH | fit:board | fit:ref:U3 | fit:net:GND | fit:pad:U3.7] [tN] [cu|all|LAYER,..] [hl NET] [on LAYER]
//! ?p X,Y [LAYER]            probe
//! ?n NET    ?u [N]    ?f [FILTER]    ?fp REF    ?i
//! drc [X0,Y0,X1,Y1]          fill   (refill zones)
//! ck NAME   rs NAME   diff NAME   undo   redo   save [PATH]
//! # comment
//! ```

pub mod generated;
pub mod serve;
pub mod short;

use std::sync::Arc;
use ticad_engine::command::{Dispatch, Params};
use ticad_engine::handle::EngineHandle;
use ticad_engine::invocation::{with_origin, Origin};
use ticad_core::ChangeSet;
use ticad_engine::{parse_xy, Engine, Reply};

/// Where tl runs its commands: an engine on this thread, or the commit thread behind an
/// `EngineHandle` (`&EngineHandle` is the handle form). Everything tl needs goes through here.
pub trait Tl {
    /// Run a registry command with route-step images off (tl replies are text).
    fn tl_invoke(&mut self, id: &str, params: Params) -> Reply;
    /// The command registry the commands resolve against.
    fn tl_registry(&mut self) -> Option<Arc<dyn Dispatch>>;
    /// The board's revision and file path, or None when no board is open.
    fn tl_rev_path(&mut self) -> Option<(u64, String)>;
    /// The open board as `.kicad_pcb` text.
    fn tl_board_text(&mut self) -> Option<String>;
    /// The revision, path and text of the open board, read together so they agree.
    fn tl_board(&mut self) -> Option<(u64, String, String)> {
        let (rev, path) = self.tl_rev_path()?;
        let text = self.tl_board_text()?;
        Some((rev, path, text))
    }
    /// A change subscription for one client: every later change set arrives on it.
    fn tl_changes(&mut self) -> Option<std::sync::mpsc::Receiver<Arc<ChangeSet>>> {
        None
    }
}

impl Tl for Engine {
    fn tl_invoke(&mut self, id: &str, params: Params) -> Reply {
        let saved = self.route_image.enabled;
        self.route_image.enabled = false;
        let out = with_origin(Origin::Tl, || self.invoke(id, params));
        self.route_image.enabled = saved;
        out
    }
    fn tl_registry(&mut self) -> Option<Arc<dyn Dispatch>> {
        // A front end that did not install a registry gets the standard one.
        if self.dispatcher().is_none() {
            self.set_dispatch(Arc::new(ticad_edit::commands::registry()));
        }
        self.dispatcher()
    }
    fn tl_rev_path(&mut self) -> Option<(u64, String)> {
        self.session.as_ref().map(|s| (s.rev(), s.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default()))
    }
    fn tl_board_text(&mut self) -> Option<String> {
        self.session.as_ref().map(|s| s.to_kicad_string())
    }
    fn tl_changes(&mut self) -> Option<std::sync::mpsc::Receiver<Arc<ChangeSet>>> {
        self.session.as_mut().map(|s| s.subscribe())
    }
}

impl Tl for &EngineHandle {
    fn tl_invoke(&mut self, id: &str, params: Params) -> Reply {
        match self.invoke_tl(id, params).recv() {
            Ok(r) => r,
            Err(_) => Reply::error("commit thread stopped"),
        }
    }
    fn tl_registry(&mut self) -> Option<Arc<dyn Dispatch>> {
        self.dispatcher()
    }
    fn tl_rev_path(&mut self) -> Option<(u64, String)> {
        // From the newest snapshot: a look never waits behind a command that is running.
        let path = EngineHandle::path(self);
        self.latest().map(|s| (s.rev, path.map(|p| p.display().to_string()).unwrap_or_default()))
    }
    fn tl_board_text(&mut self) -> Option<String> {
        self.query(|e| e.session.as_ref().map(|s| s.to_kicad_string())).flatten()
    }
    fn tl_board(&mut self) -> Option<(u64, String, String)> {
        self.query(|e| e.session.as_ref().map(|s| (s.rev(), s.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default(), s.to_kicad_string()))).flatten()
    }
    fn tl_changes(&mut self) -> Option<std::sync::mpsc::Receiver<Arc<ChangeSet>>> {
        EngineHandle::changes(self)
    }
}

/// A new engine with the standard registry and the plugins of this user's plugin path, which is
/// what a front end starts with. (`Engine::new` has no registry; tl then runs the core commands only.)
pub fn front_end_engine() -> Engine {
    let mut e = Engine::new();
    e.set_dispatch(std::sync::Arc::new(ticad_edit::commands::registry_from_environment()));
    e
}

/// `outline X0,Y0 X1,Y1 [rR]` or `outline poly X,Y X,Y X,Y ...`
pub fn parse_outline(rest: &[&str]) -> Result<ticad_engine::Outline, String> {
    let usage = "outline X0,Y0 X1,Y1 [rRADIUS]   or   outline poly X,Y X,Y X,Y ...".to_string();
    if rest.first() == Some(&"poly") {
        let pts: Option<Vec<(f64, f64)>> = rest[1..].iter().map(|p| parse_xy(p)).collect();
        return pts.filter(|v| v.len() >= 3).map(ticad_engine::Outline::Poly).ok_or(usage);
    }
    let (Some(a), Some(b)) = (rest.first().and_then(|p| parse_xy(p)), rest.get(1).and_then(|p| parse_xy(p))) else { return Err(usage) };
    let r = rest.get(2).and_then(|x| x.strip_prefix('r')).map(|x| x.parse::<f64>().map_err(|_| usage.clone())).transpose()?.unwrap_or(0.0);
    Ok(ticad_engine::Outline::Rect { x0: a.0, y0: a.1, x1: b.0, y1: b.1, r })
}

/// Result of executing one line.
#[derive(Clone, Default)]
pub struct LineResult {
    pub line: String,
    pub reply: Reply,
    /// The model should see this before continuing (rejection, error, view, query).
    pub needs_attention: bool,
    /// Show the whole reply in summaries even though the script carries on.
    pub full: bool,
}

fn need(reply: Reply) -> LineResult {
    LineResult { line: String::new(), reply, needs_attention: true, full: false }
}
fn quiet(reply: Reply) -> LineResult {
    let attention = reply.is_error;
    LineResult { line: String::new(), reply, needs_attention: attention, full: false }
}
/// A report the model should read, from a line that should not stop the script (outline,
/// place, netlist): it keeps going unless it failed, and the summary shows the whole text.
fn report(reply: Reply) -> LineResult {
    let attention = reply.is_error;
    LineResult { line: String::new(), reply, needs_attention: attention, full: true }
}

/// Execute one line of tl.
pub fn exec_line<X: Tl + ?Sized>(e: &mut X, line: &str) -> Option<LineResult> {
    let l = line.split_once('#').map_or(line, |(a, _)| a).trim();
    if l.is_empty() {
        return None;
    }
    let toks: Vec<&str> = l.split_whitespace().collect();
    let mut r = run(e, &toks, l, line);
    r.line = l.to_owned();
    Some(r)
}

/// Four or more words starting with a plain word that is not a command: prose, not tl.
fn is_prose(toks: &[&str]) -> bool {
    toks.len() >= 4 && toks[0].chars().next().is_some_and(|c| c.is_alphabetic()) && toks[0].chars().all(|c| c.is_alphanumeric() || c == '\'' || c == ',')
}

/// Runs the tl word of a line: a short form, `done`, or a registry ID or alias.
/// `raw` is the line without its comment (short forms); `full` is the original, for registry
/// commands whose quoted values may contain `#`.
fn run<X: Tl + ?Sized>(e: &mut X, toks: &[&str], raw: &str, full: &str) -> LineResult {
    let cmd = toks[0];
    let rest = &toks[1..];
    // Route-step images are suppressed in the language (`Tl::tl_invoke`): the model asks with ?v.
    match short::find(cmd) {
        Some(sf) => short_form(e, sf, cmd, rest),
        None => match cmd {
            "done" => quiet(Reply::text("done")),
            _ => match generated::exec(e, full) {
                Some(reply) => quiet(reply),
                None if is_prose(toks) => quiet(Reply::text("(note ignored)")),
                None => need(Reply::error(format!("unknown command '{raw}'"))),
            },
        },
    }
}

/// A short form: its rewritten command line runs through the registry.
fn short_form<X: Tl + ?Sized>(e: &mut X, sf: &short::ShortForm, cmd: &str, rest: &[&str]) -> LineResult {
    let reply = match (sf.rewrite)(cmd, rest) {
        Ok(line) => generated::exec(e, &line).unwrap_or_else(|| Reply::error(format!("no registry command for '{cmd}'"))),
        Err(m) => Reply::error(m),
    };
    match sf.attention {
        short::Attention::Quiet => quiet(reply),
        short::Attention::Need => need(reply),
        short::Attention::Report => report(reply),
    }
}

/// Feeds streamed text, executing each completed line.
#[derive(Default)]
pub struct StreamExec {
    buf: String,
    /// Text consumed so far (exactly what was executed, line by line).
    pub consumed: String,
    /// Manual routing only: reject auto-routing commands (`>>`, `>!`, `?alt`, `pick`).
    pub manual: bool,
    /// Further commands refused in this session (e.g. coordinate queries in a vision test).
    pub deny: Vec<String>,
    /// Batch queries: only rejected or failed lines stop the stream; query and view results
    /// are still returned in full, at the end of the turn.
    pub batch_queries: bool,
}

/// Commands that hand routing to the engine rather than the model: their tl words.
pub const AUTO_COMMANDS: [&str; 5] = [">>", ">!", "?alt", "pick", "fin"];
/// The same commands by registry ID.
pub const AUTO_IDS: [&str; 6] = ["route.auto", "route.shove", "route.variants", "route.pick", "route.finish", "route.selected"];

/// `exec_line`, optionally refusing the auto-routing commands and any denied commands.
pub fn exec_line_mode<X: Tl + ?Sized>(e: &mut X, line: &str, manual: bool) -> Option<LineResult> {
    exec_line_filtered(e, line, manual, &[])
}

/// The filters look at every name of the first word (its tl word, registry ID, aliases and the
/// short forms of that ID), so denying `?p` also refuses `query.probe` and `probe`.
pub fn exec_line_filtered<X: Tl + ?Sized>(e: &mut X, line: &str, manual: bool, deny: &[String]) -> Option<LineResult> {
    let l = line.split_once('#').map_or(line, |(a, _)| a).trim();
    if let Some(c) = l.split_whitespace().next() {
        let names = if manual || !deny.is_empty() { generated::names(e, c) } else { Vec::new() };
        let auto = manual && names.iter().any(|n| AUTO_COMMANDS.contains(&n.as_str()) || AUTO_IDS.contains(&n.as_str()));
        let denied = deny.iter().any(|d| names.iter().any(|n| d == n || d.strip_suffix('*').is_some_and(|p| n.starts_with(p))));
        let msg = if auto {
            Some("auto-routing is disabled in this session: route manually with > segments and v vias".to_string())
        } else if denied {
            Some(format!("'{c}' is not available in this session"))
        } else {
            deny.iter()
                .filter_map(|d| d.strip_prefix('~'))
                .find(|d| l.contains(d))
                .map(|d| format!("'{d}' is not available in this session"))
        };
        if let Some(m) = msg {
            let mut r = need(Reply::error(m));
            r.line = l.to_owned();
            return Some(r);
        }
    }
    exec_line(e, line)
}

impl StreamExec {
    /// Push a chunk; returns results for every line completed by it. Stops at the first result
    /// needing attention (remaining buffered text is discarded: the model must react first).
    pub fn push<X: Tl + ?Sized>(&mut self, e: &mut X, chunk: &str) -> (Vec<LineResult>, bool) {
        self.buf.push_str(chunk);
        let mut out = Vec::new();
        while let Some(nl) = self.buf.find('\n') {
            let line: String = self.buf.drain(..=nl).collect();
            self.consumed.push_str(&line);
            if let Some(r) = exec_line_filtered(e, line.trim_end(), self.manual, &self.deny) {
                let stop = if self.batch_queries { r.reply.is_error } else { r.needs_attention };
                out.push(r);
                if stop {
                    self.buf.clear();
                    return (out, true);
                }
            }
        }
        (out, false)
    }

    /// End of stream: execute any final unterminated line.
    pub fn finish<X: Tl + ?Sized>(&mut self, e: &mut X) -> Vec<LineResult> {
        let rest = std::mem::take(&mut self.buf);
        self.consumed.push_str(&rest);
        exec_line_filtered(e, rest.trim_end(), self.manual, &self.deny).into_iter().collect()
    }
}

/// Run a whole script; stops at the first line that needs attention unless `keep_going`.
pub fn exec_script<X: Tl + ?Sized>(e: &mut X, script: &str, keep_going: bool) -> Vec<LineResult> {
    let mut out = Vec::new();
    for line in script.lines() {
        if let Some(r) = exec_line(e, line) {
            let stop = r.reply.is_error && !keep_going;
            out.push(r);
            if stop {
                break;
            }
        }
    }
    out
}

/// Terse acknowledgement for a result the model does not need to react to.
fn ack(text: &str) -> String {
    let first = text.lines().next().unwrap_or("");
    if let Some(rest) = first.strip_prefix("ACCEPT head ") {
        // "ACCEPT head X,Y on L | reached pad P ..." -> "ok X,Y [P]"
        let head = rest.split(" on ").next().unwrap_or("");
        let pad = first.split("reached pad ").nth(1).and_then(|p| p.split_whitespace().next());
        return match pad {
            Some(p) => format!("ok {head} reached {p}"),
            None => "ok".into(),
        };
    }
    if first.starts_with("route started") {
        let layer = first.split(" on ").nth(1).and_then(|x| x.split_whitespace().next()).unwrap_or("");
        let target = first.split("targets: ").nth(1).and_then(|t| t.split(" (").next()).unwrap_or("");
        return format!("ok {layer}{}", if target.is_empty() { String::new() } else { format!(" -> {target}") });
    }
    if let Some(rest) = first.strip_prefix("committed ") {
        let net = rest.split("net unrouted: ").nth(1).and_then(|x| x.split(';').next()).unwrap_or("");
        let board = rest.split("board unrouted: ").nth(1).unwrap_or("");
        return format!("ok (net left {net}, board left {board})");
    }
    first.to_owned()
}

/// Compact transcript of results for feeding back to a model: full text where the model must
/// react (rejections, errors, queries), terse acks elsewhere.
pub fn summarize(results: &[LineResult]) -> String {
    let mut s = String::new();
    for r in results {
        let body = if r.needs_attention || r.reply.is_error || r.full { r.reply.text.trim_end().to_owned() } else { ack(&r.reply.text) };
        s.push_str(&format!("{} => {}\n", r.line, body));
        if let Some(w) = &r.reply.warning {
            s.push_str(w.trim_end());
            s.push('\n');
        }
    }
    s
}
