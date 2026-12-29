use crate::budget::Budget;
use crate::{ElaborationError, Result};
use sat_types::Lit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DratFormat {
    Text,
    Binary,
}

/// Text: whitespace-separated signed decimal literals, `0` terminator,
/// optional `d` prefix for deletions. Binary: `a`/`d`, minimal unsigned
/// LEB128 codes `2*abs(lit) + (lit < 0)`, then a zero byte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DratArtifact {
    pub format: DratFormat,
    pub bytes: Vec<u8>,
}

pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
    format: DratFormat,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8], format: DratFormat) -> Self {
        Self { bytes, format }
    }

    pub fn next(&mut self, budget: &mut Budget) -> Result<Option<(bool, Vec<Lit>)>> {
        if self.format == DratFormat::Text {
            self.bytes = self.bytes.trim_ascii_start();
        }
        let Some((&tag, rest)) = self.bytes.split_first() else { return Ok(None) };
        let delete = tag == b'd';
        match self.format {
            DratFormat::Text if delete => {
                if !rest.first().is_some_and(u8::is_ascii_whitespace) {
                    return Err(ElaborationError::InvalidDrat);
                }
                self.bytes = rest;
            }
            DratFormat::Text => {}
            DratFormat::Binary if delete || tag == b'a' => self.bytes = rest,
            DratFormat::Binary => return Err(ElaborationError::InvalidDrat),
        }
        let mut clause = Vec::new();
        loop {
            let lit = match self.format {
                DratFormat::Text => self.text()?,
                DratFormat::Binary => self.binary()?,
            };
            let Some(lit) = lit else { return Ok(Some((delete, clause))) };
            budget.variables(lit.var().index() + 1)?;
            budget.visit(1)?;
            clause.push(lit);
        }
    }

    fn text(&mut self) -> Result<Option<Lit>> {
        let bytes = self.bytes.trim_ascii_start();
        let end = bytes.iter().position(u8::is_ascii_whitespace).unwrap_or(bytes.len());
        self.bytes = &bytes[end..];
        let token = &bytes[..end];
        if token == b"0" {
            return Ok(None);
        }
        std::str::from_utf8(token)
            .ok()
            .and_then(|s| s.parse().ok())
            .and_then(Lit::from_dimacs)
            .map(Some)
            .ok_or(ElaborationError::InvalidDrat)
    }

    fn binary(&mut self) -> Result<Option<Lit>> {
        let mut code = 0u32;
        for shift in (0..=28).step_by(7) {
            let (&byte, rest) = self.bytes.split_first().ok_or(ElaborationError::InvalidDrat)?;
            self.bytes = rest;
            if byte == 0 {
                return if shift == 0 { Ok(None) } else { Err(ElaborationError::InvalidDrat) };
            }
            if shift == 28 && byte > 15 {
                return Err(ElaborationError::InvalidDrat);
            }
            code |= u32::from(byte & 127) << shift;
            if byte & 128 == 0 {
                // The internal code differs from the DRAT code by exactly 2.
                return code.checked_sub(2).map(Lit::from_code).map(Some).ok_or(ElaborationError::InvalidDrat);
            }
        }
        Err(ElaborationError::InvalidDrat)
    }
}
