//! A streaming XML writer and the decimal text of lengths, for the IPC-2581 writer.

use std::io::{self, Write};

use ticad_model::Nm;

/// Selects the unit of every length in the file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Units {
    #[default]
    Millimetre,
    Inch,
    Micron,
}

impl Units {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "mm" | "millimetre" | "millimeter" => Ok(Self::Millimetre),
            "in" | "inch" => Ok(Self::Inch),
            "um" | "micron" => Ok(Self::Micron),
            other => Err(format!("setting `units`: unknown units `{other}` (expected mm, inch or micron)")),
        }
    }

    /// Returns the name the schema uses.
    pub fn name(self) -> &'static str {
        match self {
            Self::Millimetre => "MILLIMETER",
            Self::Inch => "INCH",
            Self::Micron => "MICRON",
        }
    }

    fn nanometres(self) -> i128 {
        match self {
            Self::Millimetre => 1_000_000,
            Self::Inch => 25_400_000,
            Self::Micron => 1_000,
        }
    }
}

/// Returns `nm` in `units` with `places` decimals, rounded half away from zero. The arithmetic
/// is exact, so the text depends on no floating-point rounding.
pub fn length(nm: Nm, units: Units, places: u32) -> String {
    let scale = 10i128.pow(places);
    let unit = units.nanometres();
    let value = (i128::from(nm).abs() * scale + unit / 2) / unit;
    let sign = if nm < 0 && value != 0 { "-" } else { "" };
    if places == 0 {
        return format!("{sign}{value}");
    }
    let width = places as usize;
    format!("{sign}{}.{:0width$}", value / scale, value % scale)
}

/// Writes elements to `out` as they come, so no whole-file string exists.
pub struct Xml<W: Write> {
    out: W,
    open: Vec<&'static str>,
}

impl<W: Write> Xml<W> {
    pub fn new(mut out: W) -> io::Result<Self> {
        out.write_all(b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n")?;
        Ok(Self { out, open: Vec::new() })
    }

    fn tag(&mut self, name: &str, attrs: &[(&str, &str)], end: &str) -> io::Result<()> {
        write!(self.out, "{:1$}<{name}", "", self.open.len() * 2)?;
        for (key, value) in attrs {
            write!(self.out, " {key}=\"")?;
            for c in value.chars() {
                match c {
                    '&' => self.out.write_all(b"&amp;")?,
                    '<' => self.out.write_all(b"&lt;")?,
                    '>' => self.out.write_all(b"&gt;")?,
                    '"' => self.out.write_all(b"&quot;")?,
                    // XML 1.0 has no form for most control characters.
                    c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
                    c => write!(self.out, "{c}")?,
                }
            }
            self.out.write_all(b"\"")?;
        }
        writeln!(self.out, "{end}")
    }

    /// Writes a start tag; [`Xml::close`] ends the element.
    pub fn open(&mut self, name: &'static str, attrs: &[(&str, &str)]) -> io::Result<()> {
        self.tag(name, attrs, ">")?;
        self.open.push(name);
        Ok(())
    }

    /// Writes an element without children.
    pub fn leaf(&mut self, name: &str, attrs: &[(&str, &str)]) -> io::Result<()> {
        self.tag(name, attrs, "/>")
    }

    pub fn close(&mut self) -> io::Result<()> {
        let name = self.open.pop().expect("an element is open");
        writeln!(self.out, "{:1$}</{name}>", "", self.open.len() * 2)
    }

    pub fn finish(mut self) -> io::Result<()> {
        self.out.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_rounds_exactly_and_keeps_the_sign() {
        assert_eq!(length(1_234_567, Units::Millimetre, 6), "1.234567");
        assert_eq!(length(-1_500, Units::Millimetre, 3), "-0.002");
        assert_eq!(length(-400, Units::Millimetre, 3), "0.000");
        assert_eq!(length(25_400_000, Units::Inch, 4), "1.0000");
        assert_eq!(length(2_500, Units::Micron, 0), "3");
    }

    #[test]
    fn attributes_are_escaped() {
        let mut buf = Vec::new();
        let mut x = Xml::new(&mut buf).unwrap();
        x.leaf("A", &[("n", "<a&\"b\u{1}>")]).unwrap();
        x.finish().unwrap();
        assert!(String::from_utf8(buf).unwrap().ends_with("<A n=\"&lt;a&amp;&quot;b&gt;\"/>\n"));
    }
}
