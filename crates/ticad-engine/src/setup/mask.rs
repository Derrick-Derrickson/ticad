//! Validation for board-level solder mask, paste and via tenting settings (T2.423,
//! REQ_BRD_075, REQ_BRD_076, REQ_BRD_077).

use ticad_model::Value;

/// Validate a board-level mask, paste or via tenting design setting value before emitting an `Op`.
pub fn validate_setting(cmd: &str, name: &str, value: &Value) -> Result<(), String> {
    match (name, value) {
        ("rules.min_mask_web", Value::Length(n)) if *n < 0 => {
            Err(format!("{cmd}: {name}: minimum mask web must be non-negative"))
        }
        ("rules.mask_to_copper_clearance", Value::Length(n)) if *n < 0 => {
            Err(format!("{cmd}: {name}: mask-to-copper clearance must be non-negative"))
        }
        ("rules.pad_to_paste_ratio", Value::Float(r)) if !r.is_finite() || !(-1.0..=1.0).contains(r) => {
            Err(format!("{cmd}: {name}: paste clearance ratio must be between -1.0 and 1.0"))
        }
        _ => Ok(()),
    }
}
