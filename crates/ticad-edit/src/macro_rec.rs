//! Macro recording and replay (`macro.record`, `macro.stop`, `macro.save`, `macro.play`)
//! for REQ_UI_234 (ARCH_UI_014, ARCH_API_002).
//!
//! Recording captures canonical tl echo lines emitted by the command registry, plus resolved
//! board-space tool point inputs as `# point <x> <y>` comments, never screen positions.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::tl::{parse_line, strip_comment};
use std::path::Path;
use std::sync::{Arc, Mutex};
use ticad_engine::{Engine, Reply};
use ticad_model::units::{fmt_mm, Point};

#[derive(Debug, Default)]
struct MacroState {
    recording: bool,
    playing: bool,
    invoke_depth: usize,
    lines: Vec<String>,
}

/// Shared handle for macro recording and playback state.
#[derive(Clone, Debug, Default)]
pub struct MacroHandle(Arc<Mutex<MacroState>>);

/// RAII guard for a `Registry::invoke` frame on [`MacroHandle`].
pub struct InvokeGuard(MacroHandle);

impl Drop for InvokeGuard {
    fn drop(&mut self) {
        if let Ok(mut g) = self.0.0.lock() {
            g.invoke_depth = g.invoke_depth.saturating_sub(1);
        }
    }
}

struct PlayGuard {
    handle: MacroHandle,
    saved_depth: usize,
}

impl Drop for PlayGuard {
    fn drop(&mut self) {
        if let Ok(mut g) = self.handle.0.lock() {
            g.playing = false;
            g.invoke_depth = self.saved_depth;
        }
    }
}

impl MacroHandle {
    pub fn new() -> Self {
        Self::default()
    }

    /// Begin a new macro recording, clearing any previously recorded lines.
    pub fn start(&self) -> Result<(), String> {
        let mut g = self.0.lock().unwrap();
        if g.recording {
            return Err("macro.record: already recording".into());
        }
        g.recording = true;
        g.lines.clear();
        Ok(())
    }

    /// Stop recording and return the number of recorded lines.
    pub fn stop(&self) -> Result<usize, String> {
        let mut g = self.0.lock().unwrap();
        if !g.recording {
            return Err("macro.stop: not recording".into());
        }
        g.recording = false;
        Ok(g.lines.len())
    }

    /// Whether macro recording is currently active.
    pub fn is_recording(&self) -> bool {
        self.0.lock().unwrap().recording
    }

    /// Snapshot of the recorded lines so far.
    pub fn lines(&self) -> Vec<String> {
        self.0.lock().unwrap().lines.clone()
    }

    /// Number of recorded lines so far.
    pub fn line_count(&self) -> usize {
        self.0.lock().unwrap().lines.len()
    }

    /// Truncate recorded lines back to `len` (used when an outer batch aborts).
    pub fn truncate(&self, len: usize) {
        if let Ok(mut g) = self.0.lock() {
            g.lines.truncate(len);
        }
    }

    /// Enter a `Registry::invoke` frame; only top-level frames (`invoke_depth <= 1`) record lines.
    pub fn enter_invoke(&self) -> InvokeGuard {
        let mut g = self.0.lock().unwrap();
        g.invoke_depth += 1;
        InvokeGuard(self.clone())
    }

    /// Append a canonical tl line if recording is active and at a top-level invocation.
    pub fn record_line(&self, line: &str) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return;
        }
        let mut g = self.0.lock().unwrap();
        if g.recording && g.invoke_depth <= 1 {
            g.lines.push(trimmed.to_owned());
        }
    }

    /// Record a board-space tool point input (typed or clicked) as resolved coordinates.
    pub fn record_point(&self, point: Point) {
        let mut g = self.0.lock().unwrap();
        if g.recording && !g.playing {
            g.lines
                .push(format!("# point {} {}", fmt_mm(point.x), fmt_mm(point.y)));
        }
    }

    /// Format the recorded lines as a plain tl script.
    pub fn to_tl_script(&self) -> String {
        let g = self.0.lock().unwrap();
        if g.lines.is_empty() {
            String::new()
        } else {
            format!("{}\n", g.lines.join("\n"))
        }
    }

    /// Save the recorded tl script to `path`, returning the number of lines written.
    pub fn save(&self, path: &Path) -> Result<usize, String> {
        let (count, text) = {
            let g = self.0.lock().unwrap();
            let text = if g.lines.is_empty() {
                String::new()
            } else {
                format!("{}\n", g.lines.join("\n"))
            };
            (g.lines.len(), text)
        };
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("macro.save: cannot create directory for '{}': {e}", path.display()))?;
        }
        std::fs::write(path, text)
            .map_err(|e| format!("macro.save: cannot write '{}': {e}", path.display()))?;
        Ok(count)
    }

    fn begin_play(&self) -> Result<PlayGuard, String> {
        let mut g = self.0.lock().unwrap();
        if g.playing {
            return Err("macro.play: recursive playback is not allowed".into());
        }
        let saved_depth = g.invoke_depth;
        g.playing = true;
        // Reset depth for the playback loop so each replayed top-level command is recorded
        // when an outer recording is active, while nested calls inside it are not.
        g.invoke_depth = 0;
        Ok(PlayGuard {
            handle: self.clone(),
            saved_depth,
        })
    }
}

fn play_script(engine: &mut Engine, reg: &Registry, file: &str, source: &str) -> Reply {
    let _guard = match reg.macro_rec().begin_play() {
        Ok(g) => g,
        Err(e) => return Reply::error(e),
    };
    let mut count = 0usize;
    for (idx, raw) in source.lines().enumerate() {
        let line_no = idx + 1;
        let stripped = strip_comment(raw).trim();
        if stripped.is_empty() {
            continue;
        }
        match parse_line(reg, raw) {
            Ok(Some((id, params))) => {
                if id == "macro.play" {
                    return Reply::error(format!(
                        "macro.play: line {line_no}: recursive macro.play is not allowed"
                    ));
                }
                let reply = reg.invoke(engine, &id, params);
                if reply.is_error {
                    return Reply::error(format!(
                        "macro.play: line {line_no}: {}",
                        reply.text
                    ));
                }
                count += 1;
            }
            Ok(None) => {
                return Reply::error(format!(
                    "macro.play: line {line_no}: unknown command '{stripped}'"
                ));
            }
            Err(err) => {
                return Reply::error(format!("macro.play: line {line_no}: {err}"));
            }
        }
    }
    Reply::text(format!("macro played {count} command(s) from {file}"))
}

/// Register `macro.record`, `macro.stop`, `macro.save`, and `macro.play`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let rec_handle = r.macro_rec();
    let mut rec = CommandSpec::new("macro.record", "Record macro");
    rec.description = "Start recording interactive commands and tool points as a tl script.".into();
    rec.keywords = vec!["macro".into(), "record".into(), "script".into()];
    rec.menu = Some("Tools/Macro/Record".into());
    rec.example = Some("macro.record".into());
    rec.read_only = true;
    r.register(
        rec,
        Box::new(move |_, _| match rec_handle.start() {
            Ok(()) => Reply::text("macro recording started"),
            Err(e) => Reply::error(e),
        }),
    )?;

    let stop_handle = r.macro_rec();
    let mut stop = CommandSpec::new("macro.stop", "Stop macro recording");
    stop.description = "Stop recording the current macro.".into();
    stop.keywords = vec!["macro".into(), "stop".into(), "record".into()];
    stop.menu = Some("Tools/Macro/Stop".into());
    stop.example = Some("macro.stop".into());
    stop.read_only = true;
    r.register(
        stop,
        Box::new(move |_, _| match stop_handle.stop() {
            Ok(n) => Reply::text(format!("macro recording stopped ({n} line(s))")),
            Err(e) => Reply::error(e),
        }),
    )?;

    let save_handle = r.macro_rec();
    let mut save = CommandSpec::new("macro.save", "Save macro");
    save.description = "Save the recorded macro to a plain tl script file.".into();
    save.keywords = vec!["macro".into(), "save".into(), "export".into(), "tl".into()];
    save.menu = Some("Tools/Macro/Save".into());
    save.example = Some("macro.save macro.tl".into());
    save.read_only = true;
    save.params = vec![
        ParamSpec::required("file", ParamType::Text).doc("Destination path for the tl script."),
    ];
    r.register(
        save,
        Box::new(move |_, p| {
            let file = p.str("file").unwrap_or_default().trim();
            if file.is_empty() {
                return Reply::error("macro.save: file path must not be empty");
            }
            match save_handle.save(Path::new(file)) {
                Ok(n) => Reply::text(format!("macro saved {n} line(s) to {file}")),
                Err(e) => Reply::error(e),
            }
        }),
    )?;

    let mut play = CommandSpec::new("macro.play", "Play macro");
    play.description = "Replay a saved tl macro script against the open board.".into();
    play.keywords = vec!["macro".into(), "play".into(), "replay".into(), "tl".into()];
    play.menu = Some("Tools/Macro/Play".into());
    play.example = Some("macro.play macro.tl".into());
    play.params = vec![
        ParamSpec::required("file", ParamType::Text).doc("Path to the tl script to replay."),
    ];
    r.register(
        play,
        Box::new(|engine, p| {
            let file = p.str("file").unwrap_or_default().trim();
            if file.is_empty() {
                return Reply::error("macro.play: file path must not be empty");
            }
            let source = match std::fs::read_to_string(file) {
                Ok(s) => s,
                Err(e) => return Reply::error(format!("macro.play: cannot read '{file}': {e}")),
            };
            if let Some(disp) = engine.dispatcher()
                && let Some(reg) = disp.as_any().downcast_ref::<Registry>()
            {
                return play_script(engine, reg, file, &source);
            }
            let fallback = crate::commands::registry();
            play_script(engine, &fallback, file, &source)
        }),
    )
}
