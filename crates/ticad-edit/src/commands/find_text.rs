//! Text find and replace commands: `find.text`, `find.next`, `find.previous`,
//! `find.replace`, and `find.replace_all` (T2.434, REQ_UI_164, REQ_UI_165).

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};
use ticad_engine::command::Value;
use ticad_engine::find_text::{find_text, replace_all, replace_match, FindScope, TextMatch};
use ticad_engine::{EngineError, Reply};

/// Editor state for an active text search and its match cursor.
#[derive(Clone, Debug, Default)]
pub struct FindState {
    pub pattern: String,
    pub scope: FindScope,
    pub matches: Vec<TextMatch>,
    pub cursor: Option<usize>,
}

/// Thread-safe handle to [`FindState`] stored on [`Registry`].
#[derive(Clone, Debug, Default)]
pub struct FindStateHandle(Arc<Mutex<FindState>>);

impl FindStateHandle {
    pub fn set_search(&self, pattern: String, scope: FindScope, matches: Vec<TextMatch>) {
        let mut s = self.0.lock().unwrap();
        s.pattern = pattern;
        s.scope = scope;
        s.cursor = if matches.is_empty() { None } else { Some(0) };
        s.matches = matches;
    }

    pub fn step(&self, forward: bool) -> Option<(usize, usize, TextMatch)> {
        let mut s = self.0.lock().unwrap();
        let len = s.matches.len();
        if len == 0 {
            s.cursor = None;
            return None;
        }
        let next = match s.cursor {
            Some(i) if forward => (i + 1) % len,
            Some(0) => len - 1,
            Some(i) => i - 1,
            None => {
                if forward {
                    0
                } else {
                    len - 1
                }
            }
        };
        s.cursor = Some(next);
        Some((next, len, s.matches[next].clone()))
    }

    pub fn current(&self) -> Option<(String, FindScope, usize, TextMatch)> {
        let s = self.0.lock().unwrap();
        let idx = s.cursor?;
        let m = s.matches.get(idx)?.clone();
        Some((s.pattern.clone(), s.scope, idx, m))
    }

    pub fn search_query(&self) -> Option<(String, FindScope, usize)> {
        let s = self.0.lock().unwrap();
        if s.pattern.is_empty() {
            return None;
        }
        Some((s.pattern.clone(), s.scope, s.cursor.unwrap_or(0)))
    }

    pub fn refresh(&self, matches: Vec<TextMatch>, keep_index: usize) {
        let mut s = self.0.lock().unwrap();
        s.cursor = if matches.is_empty() {
            None
        } else {
            Some(keep_index.min(matches.len() - 1))
        };
        s.matches = matches;
    }

    pub fn snapshot(&self) -> FindState {
        self.0.lock().unwrap().clone()
    }
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let find_state = r.find_state();
    let view = r.view();

    {
        let fs = find_state.clone();
        let vw = view.clone();
        let mut s = CommandSpec::new("find.text", "Find text");
        s.description =
            "Find text in footprint references, values, fields, and free text.".into();
        s.keywords = vec![
            "find".into(),
            "search".into(),
            "text".into(),
            "reference".into(),
            "value".into(),
            "field".into(),
        ];
        s.menu = Some("Edit/Find Text…".into());
        s.mcp_name = Some("find_text".into());
        s.example = Some("find.text R1 in=refs".into());
        s.read_only = true;
        s.params = vec![
            ParamSpec::required("pattern", ParamType::Text).doc("Text pattern to search for."),
            ParamSpec::optional("in", ParamType::Text, Value::Text(String::new()))
                .doc("Optional scope: refs, values, fields, text, or all."),
        ];
        r.register(
            s,
            Box::new(move |e, p| {
                let res = (|| {
                    let pattern = p.str("pattern").unwrap_or("");
                    let scope = FindScope::parse(p.str("in").unwrap_or(""))?;
                    let snap = e.snapshot()?;
                    let matches = find_text(&snap, pattern, scope)?;
                    let mut out = String::new();
                    if matches.is_empty() {
                        out.push_str("no matches");
                    } else {
                        for (i, m) in matches.iter().enumerate() {
                            let _ = writeln!(out, "[{}/{}] {}", i + 1, matches.len(), m.format_line());
                        }
                    }
                    if let Some(first) = matches.first() {
                        vw.update(|v, _, _| {
                            let mut next = v.clone();
                            next.center = first.position;
                            next
                        });
                    }
                    fs.set_search(pattern.to_owned(), scope, matches);
                    Ok(out.trim_end().to_owned())
                })();
                reply(res)
            }),
        )?;
    }

    for (id, title, desc, mcp, forward) in [
        (
            "find.next",
            "Find next",
            "Step to the next text search match and centre the view on it.",
            "find_next",
            true,
        ),
        (
            "find.previous",
            "Find previous",
            "Step to the previous text search match and centre the view on it.",
            "find_previous",
            false,
        ),
    ] {
        let fs = find_state.clone();
        let vw = view.clone();
        let mut s = CommandSpec::new(id, title);
        s.description = desc.into();
        s.keywords = vec!["find".into(), "search".into(), "match".into()];
        s.menu = Some(format!("Edit/{title}"));
        s.mcp_name = Some(mcp.into());
        s.example = Some(id.into());
        s.read_only = true;
        r.register(
            s,
            Box::new(move |_e, _p| {
                let Some((idx, total, m)) = fs.step(forward) else {
                    return Reply::error(format!("{id}: no active matches (run find.text first)"));
                };
                vw.update(|v, _, _| {
                    let mut next = v.clone();
                    next.center = m.position;
                    next
                });
                Reply::text(format!("[{}/{}] {}", idx + 1, total, m.format_line()))
            }),
        )?;
    }

    {
        let fs = find_state.clone();
        let mut s = CommandSpec::new("find.replace", "Replace current text match");
        s.description = "Replace the matched text of the current search match.".into();
        s.keywords = vec!["find".into(), "replace".into(), "text".into(), "match".into()];
        s.menu = Some("Edit/Replace Text".into());
        s.mcp_name = Some("find_replace".into());
        s.example = Some("find.replace R99".into());
        s.params = vec![
            ParamSpec::required("text", ParamType::Text).doc("Replacement text."),
        ];
        r.register(
            s,
            Box::new(move |e, p| {
                let res = (|| {
                    let replacement = p.str("text").unwrap_or("");
                    let (pattern, scope, idx, target) = fs.current().ok_or_else(|| {
                        EngineError("find.replace: no active match (run find.text first)".into())
                    })?;
                    let snap = e.snapshot()?;
                    let outcome = replace_match(&snap, &target, &pattern, replacement)?;
                    if !outcome.ops.is_empty() {
                        e.apply(outcome.ops.clone())?;
                    }
                    let new_snap = e.snapshot()?;
                    if let Ok(updated) = find_text(&new_snap, &pattern, scope) {
                        fs.refresh(updated, idx);
                    }
                    Ok(outcome.summary())
                })();
                reply(res)
            }),
        )?;
    }

    {
        let fs = find_state;
        let mut s = CommandSpec::new("find.replace_all", "Replace all text matches");
        s.description = "Replace the matched text across all current search matches.".into();
        s.keywords = vec![
            "find".into(),
            "replace".into(),
            "all".into(),
            "text".into(),
            "match".into(),
        ];
        s.menu = Some("Edit/Replace All Text".into());
        s.mcp_name = Some("find_replace_all".into());
        s.example = Some("find.replace_all R99".into());
        s.params = vec![
            ParamSpec::required("text", ParamType::Text).doc("Replacement text."),
        ];
        r.register(
            s,
            Box::new(move |e, p| {
                let res = (|| {
                    let replacement = p.str("text").unwrap_or("");
                    let (pattern, scope, idx) = fs.search_query().ok_or_else(|| {
                        EngineError(
                            "find.replace_all: no active search (run find.text first)".into(),
                        )
                    })?;
                    let snap = e.snapshot()?;
                    let outcome = replace_all(&snap, &pattern, scope, replacement)?;
                    if !outcome.ops.is_empty() {
                        e.apply(outcome.ops.clone())?;
                    }
                    let new_snap = e.snapshot()?;
                    if let Ok(updated) = find_text(&new_snap, &pattern, scope) {
                        fs.refresh(updated, idx);
                    }
                    Ok(outcome.summary())
                })();
                reply(res)
            }),
        )?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use ticad_core::{with_uuid_sequence, Op};
    use ticad_engine::command::Params;
    use ticad_engine::Engine;
    use ticad_model::footprint::{Attrs, Field, Footprint, FootprintOverrides, Heights, MountType};
    use ticad_model::layer::LayerId;
    use ticad_model::pad::MaskPaste;
    use ticad_model::units::Point;
    use ticad_model::Item;

    struct TmpDir(PathBuf);

    impl TmpDir {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("ticad_cmd_find_text_{}_{tag}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TmpDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn setup(tag: &str) -> (TmpDir, Engine, Registry) {
        let dir = TmpDir::new(tag);
        let path = dir.0.join("board.kicad_pcb");
        let e = with_uuid_sequence((0x7432_3433_3400_1001, 0), || {
            let mut e = Engine::new();
            e.new_board(&path, 2, &[], None).unwrap();
            let mut fp1 = Footprint {
                lib_id: "Device:R_0805".into(),
                reference: "R1".into(),
                value: "10k_TAG".into(),
                pos: Point::mm(10.0, 20.0),
                angle: 0.0,
                layer: LayerId::F_CU,
                locked: false,
                pads: Vec::new(),
                graphics: Vec::new(),
                barcodes: Vec::new(),
                mask_paste: MaskPaste::default(),
                zones: Vec::new(),
                private_layers: Vec::new(),
                net_tie_groups: Vec::new(),
                jumper_groups: Vec::new(),
                attrs: Attrs {
                    mount: MountType::Smd,
                    ..Attrs::default()
                },
                description: String::new(),
                keywords: String::new(),
                datasheet: String::new(),
                fields: vec![
                    Field::user("Reference", "R1"),
                    Field::user("Value", "10k_TAG"),
                ],
                component_class: Vec::new(),
                heights: Heights::default(),
                embed_orientation: None,
                overrides: FootprintOverrides::default(),
                sheet_path: String::new(),
                symbol_path: String::new(),
                uuid: ticad_core::new_uuid(),
            };
            fp1.fields.push(Field::user("Note", "TAG_FIELD"));
            let mut fp2 = fp1.clone();
            fp2.uuid = ticad_core::new_uuid();
            fp2.reference = "R2".into();
            fp2.value = "22k_TAG".into();
            fp2.pos = Point::mm(40.0, 50.0);
            fp2.fields = vec![
                Field::user("Reference", "R2"),
                Field::user("Value", "22k_TAG"),
            ];
            e.apply(vec![
                Op::Add(Item::Footprint(fp1)),
                Op::Add(Item::Footprint(fp2)),
            ])
            .unwrap();
            e
        });
        let reg = crate::commands::registry();
        (dir, e, reg)
    }

    // req: REQ_UI_164
    #[test]
    fn find_next_previous_center_view_without_commit() {
        let (_dir, mut e, reg) = setup("nav");
        let rev_before = e.s_mut().unwrap().rev();

        let r = reg.invoke(
            &mut e,
            "find.text",
            Params::new().text("pattern", "TAG").text("in", "values"),
        );
        assert!(!r.is_error, "{}", r.text);
        assert!(r.text.contains("10k_TAG"));
        assert!(r.text.contains("22k_TAG"));
        // Initial search centres on match 1.
        assert_eq!(reg.view().state().center, Point::mm(10.0, 20.0));

        let r_next = reg.invoke(&mut e, "find.next", Params::new());
        assert!(!r_next.is_error, "{}", r_next.text);
        assert!(r_next.text.starts_with("[2/2]"));
        assert_eq!(reg.view().state().center, Point::mm(40.0, 50.0));

        // Wrap-around forward to [1/2].
        let r_wrap_next = reg.invoke(&mut e, "find.next", Params::new());
        assert!(!r_wrap_next.is_error, "{}", r_wrap_next.text);
        assert!(r_wrap_next.text.starts_with("[1/2]"));
        assert_eq!(reg.view().state().center, Point::mm(10.0, 20.0));

        // Wrap-around backward to [2/2].
        let r_wrap_prev = reg.invoke(&mut e, "find.previous", Params::new());
        assert!(!r_wrap_prev.is_error, "{}", r_wrap_prev.text);
        assert!(r_wrap_prev.text.starts_with("[2/2]"));
        assert_eq!(reg.view().state().center, Point::mm(40.0, 50.0));

        let r_prev = reg.invoke(&mut e, "find.previous", Params::new());
        assert!(!r_prev.is_error, "{}", r_prev.text);
        assert!(r_prev.text.starts_with("[1/2]"));
        assert_eq!(reg.view().state().center, Point::mm(10.0, 20.0));

        // Navigation makes no commit.
        assert_eq!(e.s_mut().unwrap().rev(), rev_before);
    }

    #[test]
    fn find_replace_and_replace_all_commands() {
        let (_dir, mut e, reg) = setup("rep");
        let r = reg.invoke(
            &mut e,
            "find.text",
            Params::new().text("pattern", "TAG").text("in", "all"),
        );
        assert!(!r.is_error, "{}", r.text);

        let r_rep = reg.invoke(&mut e, "find.replace", Params::new().text("text", "NEW"));
        assert!(!r_rep.is_error, "{}", r_rep.text);
        assert_eq!(e.board().unwrap().footprint("R1").unwrap().value, "10k_NEW");

        let r_all = reg.invoke(
            &mut e,
            "find.replace_all",
            Params::new().text("text", "DONE"),
        );
        assert!(!r_all.is_error, "{}", r_all.text);
        let b = e.board().unwrap();
        assert_eq!(b.footprint("R1").unwrap().field("Note").unwrap().text, "DONE_FIELD");
        assert_eq!(b.footprint("R2").unwrap().value, "22k_DONE");
    }
}
