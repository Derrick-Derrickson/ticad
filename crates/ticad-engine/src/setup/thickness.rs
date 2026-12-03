//! Board thickness calculation and target-thickness adjustment (T2.418, REQ_BRD_034,
//! REQ_BRD_035).

use crate::{mm, Engine, EngineError, R};
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_model::stack::{LayerStack, Slab, StackKind};
use ticad_model::units::Nm;

/// Result of scaling unlocked dielectric layers of a stack to meet a target thickness.
#[derive(Clone, Debug, PartialEq)]
pub struct FitResult {
    pub stack: LayerStack,
    pub adjusted_layers: usize,
    pub remainder_layer: String,
    pub remainder_nm: Nm,
}

fn unlocked_dielectric_slabs_mut(stack: &mut LayerStack) -> Vec<(String, &mut Slab)> {
    let mut slabs = Vec::new();
    for layer in &mut stack.layers {
        if layer.kind != StackKind::Dielectric {
            continue;
        }
        let name = layer.name.clone();
        if !layer.slab.thickness_locked {
            slabs.push((name.clone(), &mut layer.slab));
        }
        for sub in &mut layer.sublayers {
            if !sub.thickness_locked {
                slabs.push((name.clone(), sub));
            }
        }
    }
    slabs
}

/// Scale all dielectric slabs not marked fixed (`thickness_locked`) so that
/// [`LayerStack::total_thickness`] equals `target` in exact nanometres.
///
/// Copper, solder mask, and locked dielectric layers are never modified. Any integer-division
/// rounding remainder is added to the first unlocked dielectric layer so the total matches
/// `target` exactly.
pub fn fit_stack_thickness(stack: &LayerStack, target: Nm) -> Result<FitResult, String> {
    if target <= 0 {
        return Err("target thickness must be positive".into());
    }

    let mut next = stack.clone();
    let total_before = next.total_thickness();
    let mut slabs = unlocked_dielectric_slabs_mut(&mut next);
    if slabs.is_empty() {
        return Err(
            "cannot adjust board thickness: no unlocked dielectric layers in the stack".into(),
        );
    }

    let adjustable_sum: Nm = slabs.iter().map(|(_, s)| s.thickness).sum();
    let fixed_sum = total_before - adjustable_sum;
    if target < fixed_sum {
        return Err(format!(
            "cannot fit board thickness to {} mm: fixed layers already total {} mm",
            mm(target),
            mm(fixed_sum)
        ));
    }

    let needed = target - fixed_sum;
    let adjusted_layers = slabs.len();
    let remainder_layer = slabs[0].0.clone();

    let mut assigned_sum: Nm = 0;
    if adjustable_sum > 0 {
        for (_, slab) in &mut slabs {
            let scaled = ((slab.thickness as i128) * (needed as i128) / (adjustable_sum as i128)) as Nm;
            slab.thickness = scaled;
            assigned_sum += scaled;
        }
    } else {
        let count = slabs.len() as Nm;
        let each = needed / count;
        for (_, slab) in &mut slabs {
            slab.thickness = each;
            assigned_sum += each;
        }
    }

    let remainder_nm = needed - assigned_sum;
    slabs[0].1.thickness += remainder_nm;

    Ok(FitResult {
        stack: next,
        adjusted_layers,
        remainder_layer,
        remainder_nm,
    })
}

impl Engine {
    /// Total board thickness in nanometres summed from the layer stack (`REQ_BRD_034`).
    pub fn stack_thickness_nm(&self) -> R<Nm> {
        Ok(self.board()?.stack.total_thickness())
    }

    /// Formatted total board thickness (`stack.thickness`).
    pub fn stack_thickness(&self) -> R<String> {
        let nm = self.stack_thickness_nm()?;
        Ok(format!("{} mm ({} nm)", mm(nm), nm))
    }

    /// Scale unlocked dielectric layers so total board thickness equals `target` in one commit
    /// (`stack.fit_thickness TARGET`).
    pub fn stack_fit_thickness(&mut self, target: Nm) -> R<String> {
        let b = self.board()?;
        let fit = fit_stack_thickness(&b.stack, target).map_err(EngineError)?;
        self.apply(vec![Op::SetBoardPart(BoardPart::Stack(Box::new(fit.stack)))])?;
        Ok(format!(
            "board thickness adjusted to {} mm across {} dielectric slab(s) (rounding remainder {} nm on {})",
            mm(target),
            fit.adjusted_layers,
            fit.remainder_nm,
            fit.remainder_layer
        ))
    }
}
