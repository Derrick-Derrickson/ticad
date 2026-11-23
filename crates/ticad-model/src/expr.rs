//! Arithmetic expressions in numeric input (REQ_UI_067, ARCH_UNIT_001).
//!
//! One evaluator for every place that reads numeric text: command parameters, text fields and
//! (later) the rule language. Grammar, lowest precedence first:
//!
//! ```text
//! expr    := term (('+' | '-') term)*
//! term    := unary (('*' | '/') unary)*
//! unary   := ('-' | '+') unary | primary
//! primary := number [unit] | '(' expr ')'
//! ```
//!
//! Semantics:
//! - Values are exact rationals (`i128` numerator and denominator) in the base unit (nm or
//!   micro-degrees). Decimal literals and unit factors are exact, so sums such as `10mil+0.1mm`
//!   never touch `f64`. Division stays rational too (`1mm/3*3` is exactly `1mm`).
//! - Rounding happens once, on the final result: to the nearest base unit, ties away from zero
//!   (the same rule as `parse_length`).
//! - A bare number is dimensionless. Added to or subtracted from a length it counts as a length in
//!   the default unit; a dimensionless final result is read in the default unit, so `1+2*3` in mm
//!   is 7 mm. Length times length is an error, as is a number divided by a length. Length divided
//!   by length is a plain number.
//! - Relative forms: an expression that starts with `+`, `*` or `/` takes the current value as its
//!   left operand (`+0.5`, `*2`, `/4`). A leading `-` is an ordinary negative number. A relative
//!   form must stay a length or angle, so `/2mm` is an error.
//! - `eval_ratio` is the dimensionless form (no suffix, no relative forms) for plain numbers.

use crate::numeric::{is_blank, scan_digits, scan_suffix, LengthUnit, NumError, Udeg, UDEG_PER_DEG};
use crate::units::Nm;

#[derive(Clone, Copy)]
struct Q {
    n: i128,
    d: i128,
    /// True when the value carries the dimension of the expression (length or angle).
    dim: bool,
}

#[derive(Clone, Copy)]
enum Kind {
    Length(LengthUnit),
    Angle,
    /// Dimensionless: no unit suffix, no relative forms.
    Plain,
}

impl Kind {
    fn factor(self) -> i128 {
        match self {
            Kind::Length(u) => u.nm() as i128,
            Kind::Angle => UDEG_PER_DEG as i128,
            Kind::Plain => 1,
        }
    }
    fn noun(self) -> &'static str {
        match self {
            Kind::Length(_) => "length",
            Kind::Angle => "angle",
            Kind::Plain => "number",
        }
    }
    fn unit_factor(self, s: &str) -> Option<i128> {
        let l = s.to_ascii_lowercase();
        match self {
            Kind::Length(_) => match l.as_str() {
                "mm" => Some(LengthUnit::Mm.nm() as i128),
                "mil" => Some(LengthUnit::Mil.nm() as i128),
                "in" => Some(LengthUnit::In.nm() as i128),
                "um" => Some(LengthUnit::Um.nm() as i128),
                _ => None,
            },
            Kind::Angle => (l == "deg").then_some(UDEG_PER_DEG as i128),
            Kind::Plain => None,
        }
    }
}

fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

fn err<T>(column: usize, message: impl Into<String>) -> Result<T, NumError> {
    Err(NumError { column, message: message.into() })
}

struct Parser<'a> {
    text: &'a str,
    pos: usize,
    kind: Kind,
    seed: Option<Q>,
    depth: usize,
}

/// Maximum nesting of parentheses and chained unary signs.
const MAX_DEPTH: usize = 64;

impl Parser<'_> {
    fn col(&self, i: usize) -> usize {
        self.text[..i].chars().count() + 1
    }
    fn skip(&mut self) {
        while self.text.as_bytes().get(self.pos).is_some_and(|&c| is_blank(c)) {
            self.pos += 1;
        }
    }
    fn peek(&mut self) -> Option<u8> {
        self.skip();
        self.text.as_bytes().get(self.pos).copied()
    }
    fn big<T>(&self, at: usize) -> Result<T, NumError> {
        err(self.col(at), "number too large")
    }
    /// Reduce `n/d` to lowest terms with a positive denominator. Magnitudes beyond `i128::MAX`
    /// (including `i128::MIN`) are "number too large", never an overflow.
    fn make(&self, n: i128, d: i128, dim: bool, at: usize) -> Result<Q, NumError> {
        if d == 0 {
            return err(self.col(at), "division by zero");
        }
        let (un, ud) = (n.unsigned_abs(), d.unsigned_abs());
        let g = gcd(un, ud).max(1);
        let (rn, rd) = (un / g, ud / g);
        let (Ok(rn), Ok(rd)) = (i128::try_from(rn), i128::try_from(rd)) else {
            return self.big(at);
        };
        let neg = (n < 0) != (d < 0);
        Ok(Q { n: if neg { -rn } else { rn }, d: rd, dim })
    }
    /// Promote a bare number to the expression's dimension (default unit).
    fn promote(&self, q: Q, at: usize) -> Result<Q, NumError> {
        if q.dim {
            return Ok(q);
        }
        match q.n.checked_mul(self.kind.factor()) {
            Some(n) => self.make(n, q.d, true, at),
            None => self.big(at),
        }
    }

    fn expr(&mut self) -> Result<Q, NumError> {
        let mut l = self.term()?;
        while let Some(op @ (b'+' | b'-')) = self.peek() {
            let at = self.pos;
            self.pos += 1;
            let r = self.term()?;
            let (l2, r2) = if l.dim == r.dim { (l, r) } else { (self.promote(l, at)?, self.promote(r, at)?) };
            let (a, b) = (l2.n.checked_mul(r2.d), r2.n.checked_mul(l2.d));
            let (Some(a), Some(b), Some(d)) = (a, b, l2.d.checked_mul(r2.d)) else {
                return self.big(at);
            };
            let n = if op == b'+' { a.checked_add(b) } else { a.checked_sub(b) };
            let Some(n) = n else { return self.big(at) };
            l = self.make(n, d, l2.dim, at)?;
        }
        Ok(l)
    }

    fn term(&mut self) -> Result<Q, NumError> {
        let mut l = self.unary()?;
        while let Some(op @ (b'*' | b'/')) = self.peek() {
            let at = self.pos;
            self.pos += 1;
            let r = self.unary()?;
            let noun = self.kind.noun();
            let (n, d, dim) = if op == b'*' {
                if l.dim && r.dim {
                    return err(self.col(at), format!("cannot multiply two {noun}s"));
                }
                (l.n.checked_mul(r.n), l.d.checked_mul(r.d), l.dim || r.dim)
            } else {
                if !l.dim && r.dim {
                    return err(self.col(at), format!("cannot divide a number by a {noun}"));
                }
                (l.n.checked_mul(r.d), l.d.checked_mul(r.n), l.dim && !r.dim)
            };
            let (Some(n), Some(d)) = (n, d) else { return self.big(at) };
            l = self.make(n, d, dim, at)?;
        }
        Ok(l)
    }

    fn unary(&mut self) -> Result<Q, NumError> {
        if let Some(q) = self.seed.take() {
            return Ok(q);
        }
        if self.depth >= MAX_DEPTH {
            return err(self.col(self.pos), "expression nested too deeply");
        }
        self.depth += 1;
        let r = self.unary_inner();
        self.depth -= 1;
        r
    }

    fn unary_inner(&mut self) -> Result<Q, NumError> {
        match self.peek() {
            Some(b'-') => {
                self.pos += 1;
                let at = self.pos - 1;
                let q = self.unary()?;
                match q.n.checked_neg() {
                    Some(n) => Ok(Q { n, ..q }),
                    None => self.big(at),
                }
            }
            Some(b'+') => {
                self.pos += 1;
                self.unary()
            }
            Some(b'(') => {
                let open = self.pos;
                self.pos += 1;
                let q = self.expr()?;
                if self.peek() != Some(b')') {
                    return err(self.col(open), "unclosed '('");
                }
                self.pos += 1;
                Ok(q)
            }
            _ => self.number(),
        }
    }

    fn number(&mut self) -> Result<Q, NumError> {
        self.skip();
        let start = self.pos;
        let (mant, scale, after) = scan_digits(self.text, start)?;
        let (sfx, sfx_col, end) = scan_suffix(self.text, after)?;
        let den = 10i128.pow(scale);
        if sfx.is_empty() {
            self.pos = after;
            return self.make(mant, den, false, start);
        }
        self.pos = end;
        let Some(f) = self.kind.unit_factor(sfx) else {
            let hint = match self.kind {
                Kind::Length(_) => " (use mm, mil, in or um)",
                Kind::Angle => " (use deg)",
                Kind::Plain => " (a plain number takes no unit)",
            };
            return err(sfx_col, format!("unknown {} unit '{}'{hint}", self.kind.noun(), sfx.to_ascii_lowercase()));
        };
        match mant.checked_mul(f) {
            Some(n) => self.make(n, den, true, start),
            None => self.big(start),
        }
    }
}

fn run(expr: &str, current: i64, kind: Kind) -> Result<i64, NumError> {
    let (q, end) = parse(expr, Some(current as i128), kind)?;
    // Round once, half away from zero. `rem >= d - rem` cannot overflow (0 <= rem < d).
    let (mut quo, rem) = (q.n.unsigned_abs() / q.d as u128, q.n.unsigned_abs() % q.d as u128);
    if rem >= q.d as u128 - rem {
        quo += 1;
    }
    let quo = i128::try_from(quo).ok().map(|v| if q.n < 0 { -v } else { v });
    quo.and_then(|v| i64::try_from(v).ok()).map_or_else(|| err(end, "number too large"), Ok)
}

/// Parse and check the whole text. Returns the value (promoted to the dimension for length and
/// angle kinds) and the end column.
fn parse(expr: &str, current: Option<i128>, kind: Kind) -> Result<(Q, usize), NumError> {
    let mut p = Parser { text: expr, pos: 0, kind, seed: None, depth: 0 };
    let relative = current.is_some() && matches!(p.peek(), Some(b'+' | b'*' | b'/'));
    if let (true, Some(c)) = (relative, current) {
        p.seed = Some(Q { n: c, d: 1, dim: true });
    }
    let q = p.expr()?;
    if let Some(c) = p.peek() {
        let at = p.col(p.pos);
        let msg = if c == b')' {
            "unmatched ')'".to_string()
        } else {
            let ch = p.text[p.pos..].chars().next().unwrap_or('?');
            if ch.is_ascii() {
                format!("unexpected '{ch}'")
            } else {
                format!("'{ch}' is not an ASCII digit or letter; digit grouping and locale digits are not accepted")
            }
        };
        return err(at, msg);
    }
    let end = p.col(p.text.len());
    if relative && !q.dim {
        return err(end, format!("a relative expression must stay a {}, not a plain number", kind.noun()));
    }
    let q = if matches!(kind, Kind::Plain) { q } else { p.promote(q, p.text.len())? };
    Ok((q, end))
}

/// Evaluate a dimensionless expression to an exact reduced fraction `(numerator, denominator)`,
/// denominator positive. No unit suffix and no relative forms. For `Int` and `Num` parameters.
pub fn eval_ratio(expr: &str) -> Result<(i128, i128), NumError> {
    let (q, _) = parse(expr, None, Kind::Plain)?;
    Ok((q.n, q.d))
}

/// Evaluate a length expression. `current` is the value `+x`, `*x` and `/x` forms apply to; bare
/// numbers are read in `default_unit`. The result is rounded once, half away from zero.
pub fn eval(expr: &str, current: Nm, default_unit: LengthUnit) -> Result<Nm, NumError> {
    run(expr, current, Kind::Length(default_unit))
}

/// Evaluate an angle expression (suffix `deg`, bare numbers are degrees) to micro-degrees.
pub fn eval_angle(expr: &str, current: Udeg) -> Result<Udeg, NumError> {
    run(expr, current, Kind::Angle)
}
