//! The native ticad harness: the model writes tl (the ticad layout language) as plain text, and
//! every line runs while the response is still streaming. On a rejection, an error, or a query
//! (view/probe/...), the stream is cancelled and the results (text + image) go back as the
//! next user turn.
//!
//! The transcript is strictly **append-only**. Claude Opus 5.5 binds thinking blocks to the
//! exact conversation prefix, and append-only also keeps the prompt cache warm. After a
//! cancel we echo only complete (signed) thinking blocks plus the text that was executed.

pub mod bench;
pub mod exittest;
pub mod model;
pub mod refboard;
pub mod quiet;
pub mod scale;
pub mod toolagent;

use base64::Engine as _;
use model::{Event, Model, Usage};
use serde_json::{json, Value};
use std::sync::Arc;
use ticad_dsl::{LineResult, StreamExec};
use ticad_edit::{CommandSpec, Registry};
use ticad_engine::invocation::{with_origin, Origin};
use ticad_engine::Engine;

pub const SYSTEM: &str = include_str!("system.md");

/// The placeholder in `SYSTEM` that the generated command list replaces.
const COMMANDS_MARK: &str = "{{COMMANDS}}";

const STOP_ON_QUERY_INTRO: &str = "Each
line runs the moment you finish it. If a line is rejected, fails, or returns information (views,
probes, queries), your output is cut off there and you receive the results. So write the next
steps, then stop and look when you need to.";

const BATCH_INTRO: &str = "Each
line runs the moment you finish it. If a line is rejected or fails, your output is cut off there
and you receive the results. Queries and views (`?v`, `?p`, `?n`, `?u`, `?fp`, `drc`...) do not
interrupt you: their results all arrive together when your turn ends. So when you need
information, write every query you need in one go, then end your turn (stop writing) and wait.
Do not write commands that depend on answers you have not seen yet.";

#[derive(Clone, Debug)]
pub struct AgentConfig {
    pub model: String,
    pub effort: String,
    pub max_turns: usize,
    pub max_tokens: u32,
    /// Max images attached per user turn.
    pub images_per_turn: usize,
    pub fallbacks: bool,
    pub verbose: bool,
    /// Manual routing only (no `>>`, `>!`, `?alt`, `pick`): matches the tool-call baseline.
    pub manual: bool,
    /// Old behaviour: cut the stream at every query or view, not only at rejections.
    pub stop_on_query: bool,
    /// Commands refused in this session (and removed from the prompt's command list).
    pub deny: Vec<String>,
    /// Images kept in the conversation. Past this, the oldest are swapped for text stubs in
    /// one batch (down to half the limit), so the cache prefix breaks rarely. 0 = keep all.
    pub max_images: usize,
}

impl Default for AgentConfig {
    fn default() -> Self {
        AgentConfig { model: "claude-opus-5-5".into(), effort: "medium".into(), max_turns: 60, max_tokens: 64000, images_per_turn: 4, fallbacks: true, verbose: true, manual: false, stop_on_query: false, max_images: 12, deny: Vec::new() }
    }
}

#[derive(Debug, Default, Clone)]
pub struct RunStats {
    pub turns: usize,
    pub lines: usize,
    pub rejects: usize,
    pub images: usize,
    pub usage: Usage,
    pub finished: bool,
    pub stop: String,
    /// What each model request actually did, as tl text (one entry per request), for replay.
    pub transcript: Vec<String>,
    /// The run's operations landed on the board (see `on_branch`). False when it was discarded,
    /// or when landing it failed.
    pub accepted: bool,
}

/// The command list of the system prompt, one entry per command the session may run: its usage
/// line (the ID and parameters, which are also its tl form) and what it does. Denied IDs are left
/// out; with `manual` the auto-routing commands are left out too, as in `ticad_dsl::exec_line_mode`.
pub fn command_summary(reg: &Registry, deny: &[String], manual: bool) -> String {
    let mut out = String::new();
    for spec in reg.iter() {
        if deny.contains(&spec.id) || (manual && is_auto(spec)) {
            continue;
        }
        let what = if spec.description.is_empty() { &spec.title } else { &spec.description };
        let short = spec.tl_short.as_ref().filter(|t| **t != spec.id).map(|t| format!(" (short form: {t})")).unwrap_or_default();
        let one_line = format!("{}  {}{short}", ticad_edit::tl::usage(spec), what.trim());
        out.push_str(&format!("{}\n", one_line.replace('\n', " ")));
    }
    out
}

/// Whether `spec` is one of the auto-routing commands (by ID or by tl short form).
fn is_auto(spec: &CommandSpec) -> bool {
    ticad_dsl::AUTO_IDS.contains(&spec.id.as_str()) || spec.tl_short.as_deref().is_some_and(|t| ticad_dsl::AUTO_COMMANDS.contains(&t))
}

/// Run `body` on a copy of the board of `e`: a branch (T1.109). The copy is a fork engine, so
/// nothing the run does reaches the board of `e` until it is accepted. Accepting lands the run's
/// operations on that board as one commit titled `title`, one undo step. With `accept` false the
/// run is discarded and the board is left as it was. A landing that is refused is reported in the
/// stop reason, and the run is then not accepted.
///
/// The run drives its commands on the copy's engine directly, not through `EngineHandle` (T1.107).
/// The stream is cut and resumed on the same thread that reads it, which the handle's queue would
/// make asynchronous. Routing it through the handle is deferred until the plan agrees to that.
pub fn on_branch(e: &mut Engine, title: &str, accept: bool, body: impl FnOnce(&mut Engine) -> RunStats) -> RunStats {
    let branch = match e.s_mut() {
        Ok(s) => s.branch(),
        Err(err) => return RunStats { stop: err.0, ..Default::default() },
    };
    let base_nets = e.board().map(|b| b.nets.len()).unwrap_or(0);
    let mut work = match e.fork() {
        Ok(w) => w,
        Err(err) => return RunStats { stop: err.0, ..Default::default() },
    };
    if work.dispatcher().is_none() {
        work.set_dispatch(Arc::new(ticad_edit::commands::registry()));
    }
    let mut st = body(&mut work);
    if !accept {
        return st;
    }
    if work.s().map(|s| !s.log_complete()).unwrap_or(false) {
        st.stop = format!("{}; run not accepted: it replaced its board or restored a checkpoint made before the run, which cannot be landed as operations", st.stop);
        return st;
    }
    let (log, nets) = match work.s_mut() {
        Ok(s) => (s.take_log(), s.board.nets.get(base_nets..).unwrap_or(&[]).to_vec()),
        Err(err) => (Vec::new(), vec![format!("no board: {}", err.0)]),
    };
    let landed = (|| -> Result<(), String> {
        let mut branch = branch;
        branch.apply_run(&nets, log).map_err(|m| m.0)?;
        e.s_mut().map_err(|m| m.0)?.accept(branch, title).map_err(|m| m.0)
    })();
    match landed {
        Ok(()) => st.accepted = true,
        Err(m) => st.stop = format!("{}; run not accepted: {m}", st.stop),
    }
    st
}

/// One content block being assembled from the stream.
struct Block {
    v: Value,
    complete: bool,
}

pub struct Agent<M: Model> {
    pub model: M,
    pub cfg: AgentConfig,
    pub messages: Vec<Value>,
    system: String,
    pub stats: RunStats,
    /// The history entry title of the whole run.
    title: String,
}

impl<M: Model> Agent<M> {
    pub fn new(model: M, cfg: AgentConfig, engine: &Engine, goal: &str) -> Agent<M> {
        let info = engine.info().unwrap_or_default();
        // The route syntax is written by hand: its auto-routing lines go in manual mode.
        let syntax: String = if cfg.manual {
            SYSTEM
                .lines()
                .filter(|l| !ticad_dsl::AUTO_COMMANDS.iter().any(|c| l.trim_start().starts_with(&format!("{c} "))))
                .map(|l| format!("{l}\n"))
                .collect()
        } else {
            SYSTEM.to_string()
        };
        // The command list is generated from the registry the session dispatches to.
        let dispatch = engine.dispatcher();
        let standard;
        let reg = match dispatch.as_ref().and_then(|d| d.as_any().downcast_ref::<Registry>()) {
            Some(r) => r,
            None => {
                standard = ticad_edit::commands::registry();
                &standard
            }
        };
        let commands = command_summary(reg, &cfg.deny, cfg.manual);
        let base = syntax.replace(COMMANDS_MARK, &commands);
        let base = if cfg.stop_on_query { base } else { base.replace(STOP_ON_QUERY_INTRO, BATCH_INTRO) };
        let system = format!("{base}\n\n# Board\n{info}");
        let first = format!("Goal: {goal}\n\nWrite tl commands, one per line. Start by looking at what you need.");
        Agent { model, cfg, messages: vec![json!({"role": "user", "content": first})], system, stats: RunStats::default(), title: format!("Agent run: {goal}") }
    }

    fn body(&self) -> Value {
        let mut b = json!({
            "model": self.cfg.model,
            "max_tokens": self.cfg.max_tokens,
            "stream": true,
            "system": self.system,
            "output_config": {"effort": self.cfg.effort},
            // Auto-places the cache breakpoint on the last block: the whole append-only
            // history is cached turn over turn.
            "cache_control": {"type": "ephemeral"},
            "messages": self.messages,
        });
        let mut betas = vec![json!("thinking-binding-controls-2026-08-01")];
        // Safety net: if a block ever fails the prefix check, drop it rather than 400.
        b["thinking"] = json!({"type": "adaptive", "block_binding": {"prefix_mismatch_behavior": "drop_block"}});
        if self.cfg.fallbacks && matches!(self.cfg.model.as_str(), "claude-opus-5-5" | "claude-fable-5-1" | "claude-opus-5") {
            b["fallbacks"] = json!("default");
            betas.push(json!("server-side-fallback-2026-07-01"));
        }
        b["_betas"] = Value::Array(betas);
        b
    }

    /// Swap the oldest images for text stubs once there are more than `max_images`.
    fn trim_images(&mut self) -> usize {
        let max = self.cfg.max_images;
        let is_img = |b: &Value| b["type"] == "image";
        let total: usize = self.messages.iter().filter_map(|m| m["content"].as_array()).map(|c| c.iter().filter(|b| is_img(b)).count()).sum();
        if max == 0 || total <= max {
            return 0;
        }
        let mut drop = total - max / 2;
        let dropped = drop;
        for m in self.messages.iter_mut() {
            let Some(c) = m["content"].as_array_mut() else { continue };
            for b in c.iter_mut() {
                if drop > 0 && is_img(b) {
                    *b = json!({"type": "text", "text": "[older image removed to save context; look again with ?v if needed]"});
                    drop -= 1;
                }
            }
        }
        dropped
    }

    /// The system prompt this run sends (the route syntax, the generated command list, the board).
    pub fn system_prompt(&self) -> &str {
        &self.system
    }

    /// Run until the model writes `done`, the board is fully routed, or max_turns. The run works
    /// on a branch of the board and is accepted as one undo step (see `on_branch`).
    pub fn run(&mut self, engine: &mut Engine, log: &mut dyn FnMut(&str)) -> RunStats {
        self.run_then(engine, log, true)
    }

    /// As `run`; with `accept` false the run is discarded and the board of `engine` is unchanged.
    pub fn run_then(&mut self, engine: &mut Engine, log: &mut dyn FnMut(&str), accept: bool) -> RunStats {
        let title = self.title.clone();
        on_branch(engine, &title, accept, |work| with_origin(Origin::Agent, || self.run_turns(work, log)))
    }

    fn run_turns(&mut self, engine: &mut Engine, log: &mut dyn FnMut(&str)) -> RunStats {
        for _ in 0..self.cfg.max_turns {
            self.stats.turns += 1;
            let dropped = self.trim_images();
            if dropped > 0 && self.cfg.verbose {
                log(&format!("[context: replaced {dropped} older images with stubs]"));
            }
            let body = self.body();
            let mut blocks: Vec<Block> = Vec::new();
            let mut sx = StreamExec::default();
            sx.manual = self.cfg.manual;
            sx.batch_queries = !self.cfg.stop_on_query;
            sx.deny = self.cfg.deny.clone();
            let mut results: Vec<LineResult> = Vec::new();
            let mut cancelled = false;
            let mut done = false;
            let mut stop_reason = String::new();
            let r = self.model.stream(&body, &mut |ev| {
                match ev {
                    Event::BlockStart { index, block } => {
                        while blocks.len() <= index {
                            blocks.push(Block { v: Value::Null, complete: false });
                        }
                        blocks[index].v = block;
                    }
                    Event::ThinkingDelta { index, text } => {
                        if let Some(b) = blocks.get_mut(index) {
                            let s = b.v["thinking"].as_str().unwrap_or("").to_owned() + &text;
                            b.v["thinking"] = json!(s);
                        }
                    }
                    Event::SignatureDelta { index, sig } => {
                        if let Some(b) = blocks.get_mut(index) {
                            let s = b.v["signature"].as_str().unwrap_or("").to_owned() + &sig;
                            b.v["signature"] = json!(s);
                        }
                    }
                    Event::TextDelta { index, text } => {
                        if let Some(b) = blocks.get_mut(index) {
                            let s = b.v["text"].as_str().unwrap_or("").to_owned() + &text;
                            b.v["text"] = json!(s);
                        }
                        // `done` on its own line ends the run.
                        let (rs, stop) = sx.push(engine, &text);
                        for r in &rs {
                            if r.line == "done" {
                                done = true;
                            }
                        }
                        results.extend(rs);
                        if stop || done {
                            cancelled = true;
                            return false;
                        }
                    }
                    Event::BlockStop { index } => {
                        if let Some(b) = blocks.get_mut(index) {
                            b.complete = true;
                        }
                    }
                    Event::Stop { reason } => stop_reason = reason,
                    Event::InputJsonDelta { .. } => {}
                }
                true
            });
            match r {
                Ok(u) => self.stats.usage.add(u),
                Err(e) => {
                    log(&format!("model error: {e}"));
                    self.stats.stop = e;
                    return self.stats.clone();
                }
            }
            if !cancelled {
                results.extend(sx.finish(engine));
                if results.iter().any(|r| r.line == "done") {
                    done = true;
                }
            }
            if stop_reason == "refusal" {
                log("model refused; stopping");
                self.stats.stop = "refusal".into();
                return self.stats.clone();
            }
            // Assistant turn: echo exactly what was executed.
            let assistant = self.assistant_content(&blocks, &sx.consumed, cancelled);
            if !assistant.is_empty() {
                self.messages.push(json!({"role": "assistant", "content": assistant}));
            }
            self.stats.transcript.push(sx.consumed.clone());
            self.stats.lines += results.len();
            self.stats.rejects += results.iter().filter(|r| r.reply.is_error).count();
            let summary = ticad_dsl::summarize(&results);
            if self.cfg.verbose {
                log(&summary);
            }
            let unrouted = engine.board().map(ticad_engine::unrouted_count).unwrap_or(0);
            if done {
                self.stats.finished = true;
                self.stats.stop = format!("model done; {unrouted} unrouted");
                return self.stats.clone();
            }
            // User turn: results + status + images.
            let mut content = vec![];
            let mut text = if summary.is_empty() {
                "(no commands executed)\n".to_string()
            } else {
                summary
            };
            if let Some(r) = engine.route.as_ref() {
                text.push_str(&format!("[route active: head {} on {}, {} pending steps]\n", r.head, r.layer, r.pending_len()));
            }
            text.push_str(&format!("[board: {unrouted} unrouted]\n"));
            if !cancelled {
                text.push_str("Continue, or write `done` when finished.\n");
            }
            content.push(json!({"type": "text", "text": text}));
            for r in results.iter().rev().filter(|r| r.reply.png.is_some()).take(self.cfg.images_per_turn) {
                self.stats.images += 1;
                content.push(json!({"type": "image", "source": {"type": "base64", "media_type": "image/png",
                    "data": base64::engine::general_purpose::STANDARD.encode(r.reply.png.as_ref().unwrap())}}));
            }
            self.messages.push(json!({"role": "user", "content": content}));
        }
        self.stats.stop = "max turns".into();
        self.stats.clone()
    }

    fn assistant_content(&self, blocks: &[Block], consumed: &str, cancelled: bool) -> Vec<Value> {
        // After a mid-stream fallback, thinking/tool blocks before the last `fallback` block
        // are not echoed.
        let last_fb = blocks.iter().rposition(|b| b.v["type"] == "fallback");
        let mut out = Vec::new();
        let mut budget = consumed.len();
        for (i, b) in blocks.iter().enumerate() {
            match b.v["type"].as_str().unwrap_or("") {
                "thinking" | "redacted_thinking" => {
                    if b.complete && last_fb.is_none_or(|f| i > f) {
                        out.push(b.v.clone());
                    }
                }
                "text" => {
                    let t = b.v["text"].as_str().unwrap_or("");
                    let keep = if cancelled { &t[..floor_char(t, budget.min(t.len()))] } else { t };
                    budget = budget.saturating_sub(t.len());
                    if !keep.trim().is_empty() {
                        out.push(json!({"type": "text", "text": keep}));
                    }
                    if cancelled && budget == 0 {
                        break;
                    }
                }
                _ => {}
            }
        }
        out
    }
}

fn floor_char(s: &str, mut i: usize) -> usize {
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}
