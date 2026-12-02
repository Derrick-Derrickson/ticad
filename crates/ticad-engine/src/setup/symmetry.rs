//! Layer stack symmetry check and symmetric editing (T2.419, REQ_BRD_036, REQ_BRD_037).

use crate::{Engine, EngineError, R};
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_model::stack::{LayerStack, StackLayer};

/// One asymmetric mirror pair about the stack centre.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymmetryMismatch {
    pub layer: String,
    pub mirror: String,
    pub differences: Vec<&'static str>,
}

/// Check `stack` for layers whose type, material, or thickness differs from their mirror about
/// the stack centre. Odd layer counts treat the centre layer as its own mirror.
pub fn check_symmetry(stack: &LayerStack) -> Vec<SymmetryMismatch> {
    let n = stack.layers.len();
    let mut out = Vec::new();
    for i in 0..n / 2 {
        let j = n - 1 - i;
        let a = &stack.layers[i];
        let b = &stack.layers[j];
        let mut diffs = Vec::new();
        if a.kind != b.kind || a.sub_type != b.sub_type {
            diffs.push("type");
        }
        if a.slab.material != b.slab.material {
            diffs.push("material");
        }
        if a.thickness() != b.thickness() {
            diffs.push("thickness");
        }
        if !diffs.is_empty() {
            out.push(SymmetryMismatch {
                layer: a.name.clone(),
                mirror: b.name.clone(),
                differences: diffs,
            });
        }
    }
    out
}

/// Index of the mirror layer for `idx` when `stack.symmetric` is enabled and `idx` is not the
/// centre layer of an odd-count stack.
pub fn mirror_index(stack: &LayerStack, idx: usize) -> Option<usize> {
    if !stack.symmetric || idx >= stack.layers.len() {
        return None;
    }
    let m = stack.layers.len() - 1 - idx;
    (m != idx).then_some(m)
}

/// Format symmetry mismatches as one line per asymmetric pair.
pub fn format_mismatches(mismatches: &[SymmetryMismatch]) -> String {
    mismatches
        .iter()
        .map(|m| format!("{} <-> {}: {}", m.layer, m.mirror, m.differences.join(", ")))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Notice when symmetric mode is enabled on an already-asymmetric stack.
pub fn symmetry_note(stack: &LayerStack) -> Option<String> {
    if !stack.symmetric {
        return None;
    }
    let m = check_symmetry(stack);
    if m.is_empty() {
        None
    } else {
        Some(format!("stack is currently asymmetric:\n{}", format_mismatches(&m)))
    }
}

impl Engine {
    /// Check whether the open board's layer stack is symmetric about its centre (`stack.check_symmetry`).
    pub fn stack_check_symmetry(&self) -> R<String> {
        let b = self.board()?;
        let mismatches = check_symmetry(&b.stack);
        if mismatches.is_empty() {
            Ok("stack is symmetric".into())
        } else {
            Ok(format_mismatches(&mismatches))
        }
    }

    /// Apply a layer edit to `name`, and to its mirror layer when `stack.symmetric` is on, in one commit.
    pub fn stack_edit_layer(
        &mut self,
        name: &str,
        mut edit: impl FnMut(&mut StackLayer) -> Result<(), String>,
    ) -> R<()> {
        let mut stack = self.board()?.stack.clone();
        let idx = stack
            .layers
            .iter()
            .position(|l| l.name == name)
            .ok_or_else(|| EngineError(format!("no stack layer named {name}")))?;
        let mirror = mirror_index(&stack, idx);
        edit(&mut stack.layers[idx]).map_err(EngineError)?;
        if let Some(m) = mirror {
            edit(&mut stack.layers[m]).map_err(EngineError)?;
        }
        self.apply(vec![Op::SetBoardPart(BoardPart::Stack(Box::new(stack)))])
    }
}
