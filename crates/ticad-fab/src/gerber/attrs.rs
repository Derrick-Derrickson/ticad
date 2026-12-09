//! Gerber X2 file, aperture, and object attributes and RS-274X comment fallbacks (ARCH_OUT_002).

use std::fmt::Write as _;

/// Escape a single Gerber attribute field value per the Gerber Layer Format Specification.
///
/// Escapes `\`, `,`, `*`, `%`, and control characters using `\uXXXX` Unicode escapes so they
/// cannot collide with attribute field separators or Gerber command delimiters.
pub fn escape_attr_value(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\u005C"),
            ',' => out.push_str("\\u002C"),
            '*' => out.push_str("\\u002A"),
            '%' => out.push_str("\\u0025"),
            c if c.is_control() => {
                let code = c as u32;
                if code <= 0xFFFF {
                    let _ = write!(out, "\\u{code:04X}");
                } else {
                    let _ = write!(out, "\\U{code:08X}");
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// Pin object attribute `.P` fields: `<refdes>,<number>[,<function>]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PinAttr {
    pub refdes: String,
    pub number: String,
    pub function: Option<String>,
}

/// Copper-layer object attributes (`.N`, `.C`, `.P`) for a single Gerber drawing item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ObjectAttrs {
    pub net: Option<String>,
    pub component: Option<String>,
    pub pin: Option<PinAttr>,
}

impl ObjectAttrs {
    pub(crate) fn is_empty(&self) -> bool {
        self.net.is_none() && self.component.is_none() && self.pin.is_none()
    }
}

/// Write X2 file attributes (`%TF.*`) or plain RS-274X `G04` comments carrying the same metadata.
pub(crate) fn write_file_attributes(
    out: &mut String,
    x2: bool,
    software_ver: &str,
    function: &str,
    polarity: &str,
    project_name: &str,
) {
    let ver = escape_attr_value(software_ver);
    let proj = escape_attr_value(project_name);
    if x2 {
        let _ = writeln!(out, "%TF.GenerationSoftware,ticad,ticad,{ver}*%");
        let _ = writeln!(out, "%TF.FileFunction,{function}*%");
        let _ = writeln!(out, "%TF.FilePolarity,{polarity}*%");
        let _ = writeln!(
            out,
            "%TF.ProjectId,{proj},00000000-0000-0000-0000-000000000000,1*%"
        );
    } else {
        let _ = writeln!(out, "G04 TF.GenerationSoftware,ticad,ticad,{ver}*");
        let _ = writeln!(out, "G04 TF.FileFunction,{function}*");
        let _ = writeln!(out, "G04 TF.FilePolarity,{polarity}*");
        let _ = writeln!(
            out,
            "G04 TF.ProjectId,{proj},00000000-0000-0000-0000-000000000000,1*"
        );
    }
}

/// Write an aperture `.AperFunction` attribute (`%TA.AperFunction,...*%`) or a `G04` comment.
pub(crate) fn write_aper_function_start(out: &mut String, x2: bool, func: &str) {
    if x2 {
        let _ = writeln!(out, "%TA.AperFunction,{func}*%");
    } else {
        let _ = writeln!(out, "G04 TA.AperFunction,{func}*");
    }
}

/// Clear `.AperFunction` (`%TD.AperFunction*%`) when `x2` is enabled.
pub(crate) fn write_aper_function_end(out: &mut String, x2: bool) {
    if x2 {
        out.push_str("%TD.AperFunction*%\n");
    }
}

/// Write `%TO` object attributes before drawing an item, or `G04 TO.*` comments when `x2` is false.
pub(crate) fn write_object_attrs_start(out: &mut String, x2: bool, attrs: &ObjectAttrs) {
    let (prefix, suffix) = if x2 { ("%TO", "*%") } else { ("G04 TO", "*") };
    if let Some(net) = &attrs.net {
        let _ = writeln!(out, "{prefix}.N,{}{suffix}", escape_attr_value(net));
    }
    if let Some(comp) = &attrs.component {
        let _ = writeln!(out, "{prefix}.C,{}{suffix}", escape_attr_value(comp));
    }
    if let Some(pin) = &attrs.pin {
        let refdes = escape_attr_value(&pin.refdes);
        let number = escape_attr_value(&pin.number);
        if let Some(func) = &pin.function {
            let _ = writeln!(
                out,
                "{prefix}.P,{refdes},{number},{}{suffix}",
                escape_attr_value(func)
            );
        } else {
            let _ = writeln!(out, "{prefix}.P,{refdes},{number}{suffix}");
        }
    }
}

/// Clear `%TO` object attributes after drawing an item when `x2` is enabled.
pub(crate) fn write_object_attrs_end(out: &mut String, x2: bool, attrs: &ObjectAttrs) {
    if !x2 {
        return;
    }
    if attrs.net.is_some() {
        out.push_str("%TD.N*%\n");
    }
    if attrs.component.is_some() {
        out.push_str("%TD.C*%\n");
    }
    if attrs.pin.is_some() {
        out.push_str("%TD.P*%\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_attr_value_preserves_plain_and_escapes_delimiters() {
        assert_eq!(escape_attr_value("SIG_A"), "SIG_A");
        assert_eq!(
            escape_attr_value("a,b*c%d\\e\nf"),
            "a\\u002Cb\\u002Ac\\u0025d\\u005Ce\\u000Af"
        );
    }
}
