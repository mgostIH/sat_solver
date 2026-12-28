//! DRAT proof output (text or binary). Most solver lemmas are RUP; structured
//! variable addition also emits RAT definitions on fresh variables.

use sat_types::Lit;
use std::io::{self, BufWriter, Write};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ProofFormat {
    #[default]
    Text,
    /// The compact binary DRAT encoding (`a`/`d` bytes, variable-length literals).
    Binary,
    /// Text DRAT written directly to a caller that enforces its own byte cap.
    UnbufferedText,
}

pub(crate) struct ProofWriter {
    out: BufWriter<Box<dyn Write + Send>>,
    format: ProofFormat,
    error: Option<io::Error>,
}

impl ProofWriter {
    pub fn new(out: Box<dyn Write + Send>, format: ProofFormat) -> ProofWriter {
        let capacity = if format == ProofFormat::UnbufferedText { 0 } else { 1 << 20 };
        ProofWriter { out: BufWriter::with_capacity(capacity, out), format, error: None }
    }

    pub fn add(&mut self, lits: &[Lit]) {
        self.line(b'a', lits);
    }

    pub fn delete(&mut self, lits: &[Lit]) {
        self.line(b'd', lits);
    }

    fn line(&mut self, kind: u8, lits: &[Lit]) {
        if self.error.is_some() {
            return;
        }
        let result = match self.format {
            ProofFormat::Text | ProofFormat::UnbufferedText => write_text(&mut self.out, kind, lits),
            ProofFormat::Binary => write_binary(&mut self.out, kind, lits),
        };
        if let Err(e) = result {
            self.error = Some(e);
        }
    }

    pub fn flush(&mut self) {
        if self.error.is_none()
            && let Err(e) = self.out.flush()
        {
            self.error = Some(e);
        }
    }

    pub fn error(&self) -> Option<&io::Error> {
        self.error.as_ref()
    }
}

fn write_text(out: &mut impl Write, kind: u8, lits: &[Lit]) -> io::Result<()> {
    if kind == b'd' {
        out.write_all(b"d ")?;
    }
    for lit in lits {
        write!(out, "{lit} ")?;
    }
    out.write_all(b"0\n")
}

fn write_binary(out: &mut impl Write, kind: u8, lits: &[Lit]) -> io::Result<()> {
    let mut buf = Vec::with_capacity(2 + 5 * lits.len());
    buf.push(kind);
    for lit in lits {
        // Binary DRAT maps DIMACS literal l to 2*|l| + (l < 0), as an unsigned LEB128 varint.
        let mut u = 2 * (lit.var().index() as u64 + 1) + lit.is_negative() as u64;
        while u > 0x7f {
            buf.push((u as u8 & 0x7f) | 0x80);
            u >>= 7;
        }
        buf.push(u as u8);
    }
    buf.push(0);
    out.write_all(&buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_encoding_matches_drat_spec() {
        // Example from the DRAT-trim documentation: literal -63 encodes as 127 (0x7f),
        // literal 129 as 258 = 0x82 0x02.
        let mut buf = Vec::new();
        let lits = [Lit::from_dimacs(-63).unwrap(), Lit::from_dimacs(129).unwrap()];
        write_binary(&mut buf, b'a', &lits).unwrap();
        assert_eq!(buf, [b'a', 0x7f, 0x82, 0x02, 0]);
        buf.clear();
        write_text(&mut buf, b'd', &lits).unwrap();
        assert_eq!(buf, b"d -63 129 0\n");
    }
}
