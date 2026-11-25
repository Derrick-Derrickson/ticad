//! Pure-Rust symbol encoders for the barcode kinds (REQ_OUT_126). Each encoder returns a module
//! matrix of dark and light cells; no network and no external tool is used. Linear codes give a
//! single row of modules, which the barcode layout stretches to the bar height.

use super::barcode::{BarcodeKind, QrEcc};

/// A module matrix, row-major: `dark[row * cols + col]` is true for a dark module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Matrix {
    pub cols: usize,
    pub rows: usize,
    pub dark: Vec<bool>,
}

impl Matrix {
    /// True when the module at (`col`, `row`) is dark.
    pub fn is_dark(&self, col: usize, row: usize) -> bool {
        self.dark[row * self.cols + col]
    }
}

/// Why a content string cannot be encoded in a kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EncodeError {
    /// The content is empty; a symbol needs at least one character.
    Empty,
    /// A character the kind cannot represent.
    Charset(char),
    /// The content is longer than the kind can hold.
    TooLong,
}

impl std::fmt::Display for EncodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EncodeError::Empty => write!(f, "barcode content is empty"),
            EncodeError::Charset(c) => write!(f, "character {c:?} cannot be encoded"),
            EncodeError::TooLong => write!(f, "barcode content is too long"),
        }
    }
}

/// Encode `content` as `kind`. Code 39 has only upper-case letters, so its content is
/// upper-cased first, as the usual printing tools do. `ecc` is used by QR codes only.
pub fn encode(kind: BarcodeKind, content: &str, ecc: QrEcc) -> Result<Matrix, EncodeError> {
    if content.is_empty() {
        return Err(EncodeError::Empty);
    }
    match kind {
        BarcodeKind::Code39 => code39(&content.to_uppercase()),
        BarcodeKind::Code128 => code128(content),
        BarcodeKind::DataMatrix => data_matrix(content),
        BarcodeKind::QrCode => qr(content, ecc),
    }
}

fn linear(bits: Vec<u8>) -> Matrix {
    let dark = bits.into_iter().map(|b| b != 0).collect::<Vec<bool>>();
    Matrix {
        cols: dark.len(),
        rows: 1,
        dark,
    }
}

fn code39(content: &str) -> Result<Matrix, EncodeError> {
    for c in content.chars() {
        let ok = c.is_ascii_uppercase() || c.is_ascii_digit() || " -.$/+%".contains(c);
        if !ok {
            return Err(EncodeError::Charset(c));
        }
    }
    let sym = barcoders::sym::code39::Code39::new(content)
        .map_err(|e| barcoder_error(content, e, |one| barcoders::sym::code39::Code39::new(one).is_ok()))?;
    Ok(linear(sym.encode()))
}

/// Maps a barcoders failure to the error it means: a length failure is `TooLong`; otherwise the
/// first character that the encoder rejects on its own is named (`one` tests a single character).
fn barcoder_error(content: &str, e: barcoders::error::Error, one: impl Fn(&str) -> bool) -> EncodeError {
    match e {
        barcoders::error::Error::Length => EncodeError::TooLong,
        _ => EncodeError::Charset(content.chars().find(|c| !one(c.encode_utf8(&mut [0; 4]))).unwrap_or('?')),
    }
}

fn code128(content: &str) -> Result<Matrix, EncodeError> {
    // Character set B (printable ASCII 32 to 127), the usual choice for text.
    for c in content.chars() {
        if !(' '..='\u{7f}').contains(&c) {
            return Err(EncodeError::Charset(c));
        }
    }
    let data = format!("\u{0181}{content}");
    let sym = barcoders::sym::code128::Code128::new(&data)
        .map_err(|e| barcoder_error(content, e, |one| barcoders::sym::code128::Code128::new(format!("\u{0181}{one}")).is_ok()))?;
    Ok(linear(sym.encode()))
}

fn data_matrix(content: &str) -> Result<Matrix, EncodeError> {
    let dm = datamatrix::DataMatrix::encode_str(content, datamatrix::SymbolList::default())
        .map_err(|_| EncodeError::TooLong)?;
    let bitmap = dm.bitmap();
    let cols = bitmap.width();
    let dark: Vec<bool> = bitmap.bits().to_vec();
    let rows = dark.len() / cols.max(1);
    Ok(Matrix { cols, rows, dark })
}

fn qr(content: &str, ecc: QrEcc) -> Result<Matrix, EncodeError> {
    let level = match ecc {
        QrEcc::L => qrcode::EcLevel::L,
        QrEcc::M => qrcode::EcLevel::M,
        QrEcc::Q => qrcode::EcLevel::Q,
        QrEcc::H => qrcode::EcLevel::H,
    };
    let code =
        qrcode::QrCode::with_error_correction_level(content.as_bytes(), level).map_err(|_| EncodeError::TooLong)?;
    let cols = code.width();
    let dark = code
        .to_colors()
        .into_iter()
        .map(|c| c == qrcode::Color::Dark)
        .collect::<Vec<bool>>();
    Ok(Matrix { cols, rows: cols, dark })
}
