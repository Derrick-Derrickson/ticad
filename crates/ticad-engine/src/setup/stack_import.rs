//! Layer stack import from IPC-2581 (T4.070, REQ_LIB_177): `import.stack`.

use super::stack::{copper_change, target_copper_ids};
use crate::{Engine, EngineError, R};
use std::path::Path;
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_interop::import::ipc2581;
use ticad_model::layer::LayerId;
use ticad_model::stack::StackKind;

impl Engine {
    /// Apply the stack-up of the IPC-2581 file at `file` to the open board as one commit
    /// (`import.stack FILE`). A different copper count adds or removes inner layers; it is
    /// refused if a removed layer holds items. Returns the translation report.
    pub fn import_stack(&mut self, file: &Path) -> R<String> {
        if file.as_os_str().is_empty() {
            return Err(EngineError("import.stack: file path must not be empty".into()));
        }
        let b = self.board()?;
        let (doc, mut report) = ipc2581::read_file(file).map_err(|e| EngineError(e.0))?;
        let count = ipc2581::copper_count(&doc).map_err(|e| EngineError(e.0))?;
        let current = b.copper_stack();
        let target: Vec<LayerId> = if current.len() == count { current.clone() } else { target_copper_ids(count) };
        // A stack layer keeps the name it has now; a new one takes the canonical name.
        let names: Vec<String> = target
            .iter()
            .map(|&id| {
                b.stack
                    .layers
                    .iter()
                    .find(|l| l.kind == StackKind::Copper && b.layer_by_name(&l.name) == Some(id))
                    .map_or_else(|| id.name(), |l| l.name.clone())
            })
            .collect();
        let next = ipc2581::layer_stack(&doc, &b.stack, &names, &mut report).map_err(|e| EngineError(e.0))?;
        report.imported_objects = next.layers.len();
        let summary = format!("{} stack layers, {count} copper, from {}", next.layers.len(), file.display());
        if next == b.stack && target == current {
            return Ok(format!("{}board already has this layer stack ({summary})", report.to_text()));
        }

        let mut ops = Vec::new();
        let mut after = Vec::new();
        let mut locked_tht = false;
        let mut note = String::new();
        if target != current {
            let refusal = format!("cannot import a stack with {count} copper layers");
            let change = copper_change(b, &current, &target, None, &refusal, "first reduce the count with stack.set_copper_count and its move_to")?;
            ops = change.ops;
            after = change.after_stack;
            locked_tht = change.locked_tht;
            if !change.removed_pairs.is_empty() {
                note = format!("; removed layer pair(s): {}", change.removed_pairs.join(", "));
            }
        }
        ops.push(Op::SetBoardPart(BoardPart::Stack(Box::new(next))));
        ops.extend(after);
        if locked_tht {
            self.apply_with_lock_override(ops)?;
        } else {
            self.apply(ops)?;
        }
        Ok(format!("{}imported layer stack ({summary}){note}", report.to_text()))
    }
}
