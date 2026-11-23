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
//!   left operand (`+0.5`, `*2`, `/4`). A leading `-` is an ordinary negative number.

use crate::numeric::{LengthUnit, NumError, Udeg, UDEG_PER_DEG};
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
}

impl Kind {
    fn factor(self) -> i128 {
        match self {
            Kind::Length(u) => u.nm() as i128,
            Kind::Angle => UDEG_PER_DEG as i128,
        }
    }
    fn noun(self) -> &'static str {
        match self {
            Kind::Length(_) => "length",
            Kind::Angle => "angle",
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
        }
    }
}

fn gcd(mut a: i128, mut b: i128) -> i128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.abs()
}

fn err<T>(column: usize, message: impl Into<String>) -> Result<T, NumError> {
    Err(NumError { column, message: message.into() })
}

struct Parser<'a> {
    text: &'a str,
    pos: usize,
    kind: Kind,
    seed: Option<Q>,
}

impl Parser<'_> {
    fn col(&self, i: usize) -> usize {
        self.text[..i].chars().count() + 1
    }
    fn skip(&mut self) {
        while self.text.as_bytes().get(self.pos) == Some(&b' ') {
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
    fn make(&self, n: i128, d: i128, dim: bool, at: usize) -> Result<Q, NumError> {
        if d == 0 {
            return err(self.col(at), "division by zero");
        }
        let g = gcd(n, d).max(1);
        let s = if d < 0 { -1 } else { 1 };
        Ok(Q { n: s * n / g, d: s * d / g, dim })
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
        match self.peek() {
            Some(b'-') => {
                self.pos += 1;
                let q = self.unary()?;
                Ok(Q { n: -q.n, ..q })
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
        let b = self.text.as_bytes();
        let start = self.pos;
        let (mut mant, mut digits, mut scale, mut dot) = (0i128, 0usize, 0u32, false);
        while let Some(&c) = b.get(self.pos) {
            if c.is_ascii_digit() {
                if digits >= 30 {
                    return err(self.col(self.pos), "too many digits");
                }
                mant = mant * 10 + (c - b'0') as i128;
                digits += 1;
                scale += dot as u32;
            } else if c == b'.' && !dot {
                dot = true;
            } else if c == b',' {
                return err(
                    self.col(self.pos),
                    "',' is not accepted; the decimal separator is '.' and digits are not grouped",
                );
            } else {
                break;
            }
            self.pos += 1;
        }
        if digits == 0 {
            return match self.text[self.pos..].chars().next() {
                Some(c) => err(self.col(self.pos), format!("expected a number, found '{c}'")),
                None => err(self.col(self.pos), "expected a number"),
            };
        }
        let after = self.pos;
        self.skip();
        let sfx_start = self.pos;
        while b.get(self.pos).is_some_and(|c| c.is_ascii_alphabetic()) {
            self.pos += 1;
        }
        let sfx = &self.text[sfx_start..self.pos];
        let den = 10i128.pow(scale);
        if sfx.is_empty() {
            self.pos = after;
            return self.make(mant, den, false, start);
        }
        if (sfx == "e" || sfx == "E") && b.get(self.pos).is_some_and(|c| c.is_ascii_digit() || *c == b'-' || *c == b'+') {
            return err(self.col(sfx_start), "exponent notation ('e') is not supported");
        }
        let Some(f) = self.kind.unit_factor(sfx) else {
            let hint = match self.kind {
                Kind::Length(_) => "mm, mil, in or um",
                Kind::Angle => "deg",
            };
            return err(
                self.col(sfx_start),
                format!("unknown {} unit '{}' (use {hint})", self.kind.noun(), sfx.to_ascii_lowercase()),
            );
        };
        match mant.checked_mul(f) {
            Some(n) => self.make(n, den, true, start),
            None => self.big(start),
        }
    }
}

fn run(expr: &str, current: i64, kind: Kind) -> Result<i64, NumError> {
    let mut p = Parser { text: expr, pos: 0, kind, seed: None };
    if matches!(p.peek(), Some(b'+' | b'*' | b'/')) {
        p.seed = Some(Q { n: current as i128, d: 1, dim: true });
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
    let q = p.promote(q, p.text.len())?;
    let (mut quo, rem) = (q.n.abs() / q.d, q.n.abs() % q.d);
    if rem * 2 >= q.d {
        quo += 1;
    }
    let quo = if q.n < 0 { -quo } else { quo };
    i64::try_from(quo).or_else(|_| err(end, "number too large"))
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
