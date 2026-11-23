//! DIMACS CNF input and SAT-competition style solution I/O.

use crate::cnf::Cnf;
use crate::lit::{Lit, Var};
use crate::model::Model;
use crate::status::Status;
use std::fmt;
use std::io::{self, Write};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ParseOptions {
    /// Relaxed mode accepts what common benchmark files contain in practice:
    /// variables above the declared count, a clause count mismatch, a final
    /// clause without its terminating `0`, and the SATLIB `%` end marker.
    /// Each relaxation is reported in [`ParsedCnf::warnings`].
    pub relaxed: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct DimacsHeader {
    pub num_vars: u32,
    pub num_clauses: usize,
}

#[derive(Clone, Debug)]
pub struct ParsedCnf {
    /// The formula; its variable count is at least the declared one.
    pub cnf: Cnf,
    pub header: DimacsHeader,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    /// 1-based line number.
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for ParseError {}

struct Cursor<'a> {
    input: &'a [u8],
    pos: usize,
    line: usize,
}

impl Cursor<'_> {
    fn peek(&self) -> Option<u8> {
        self.input.get(self.pos).copied()
    }

    fn error(&self, message: impl Into<String>) -> ParseError {
        ParseError { line: self.line, message: message.into() }
    }

    /// Skips spaces and tabs (not newlines).
    fn skip_blanks(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r')) {
            self.pos += 1;
        }
    }

    fn skip_line(&mut self) {
        while let Some(b) = self.peek() {
            self.pos += 1;
            if b == b'\n' {
                self.line += 1;
                return;
            }
        }
    }

    fn word(&mut self) -> &[u8] {
        self.skip_blanks();
        let start = self.pos;
        while matches!(self.peek(), Some(b) if !b.is_ascii_whitespace()) {
            self.pos += 1;
        }
        &self.input[start..self.pos]
    }

    /// Parses a decimal integer at the cursor; the caller has checked it starts with `-` or a digit.
    ///
    /// Also returns whether the spelling is canonical: no leading zeros and no `-0`.
    /// Readers built on C's `%i` (drat-trim among them) parse `010` as octal 8, so
    /// non-canonical numbers would make a checker see a different formula.
    fn int(&mut self) -> Result<(i64, bool), ParseError> {
        let negative = self.peek() == Some(b'-');
        if negative {
            self.pos += 1;
        }
        let start = self.pos;
        let mut value: i64 = 0;
        while let Some(b @ b'0'..=b'9') = self.peek() {
            value = value * 10 + i64::from(b - b'0');
            if value > i64::from(u32::MAX) {
                return Err(self.error("integer out of range"));
            }
            self.pos += 1;
        }
        if self.pos == start {
            return Err(self.error("expected digits"));
        }
        if matches!(self.peek(), Some(b) if !b.is_ascii_whitespace()) {
            return Err(self.error(format!("unexpected character {:?} in number", self.peek().unwrap() as char)));
        }
        let leading_zero = self.pos - start > 1 && self.input[start] == b'0';
        let canonical = !leading_zero && !(negative && value == 0);
        Ok((if negative { -value } else { value }, canonical))
    }
}

fn parse_header(cur: &mut Cursor<'_>) -> Result<DimacsHeader, ParseError> {
    cur.pos += 1; // 'p'
    if !matches!(cur.peek(), Some(b' ' | b'\t')) || cur.word() != b"cnf" {
        return Err(cur.error("expected 'p cnf <vars> <clauses>'"));
    }
    let mut numbers = [0i64; 2];
    for n in &mut numbers {
        cur.skip_blanks();
        if !matches!(cur.peek(), Some(b'0'..=b'9')) {
            return Err(cur.error("expected 'p cnf <vars> <clauses>'"));
        }
        let (value, canonical) = cur.int()?;
        if !canonical {
            return Err(cur.error("header numbers must not have leading zeros"));
        }
        *n = value;
    }
    cur.skip_blanks();
    if !matches!(cur.peek(), None | Some(b'\n')) {
        return Err(cur.error("trailing characters after header"));
    }
    if numbers[0] > i64::from(Var::MAX_INDEX + 1) {
        return Err(cur.error("too many variables"));
    }
    Ok(DimacsHeader { num_vars: numbers[0] as u32, num_clauses: numbers[1] as usize })
}

/// Parses a DIMACS CNF file held in memory.
///
/// Comment lines start with `c` and may appear anywhere. Strict mode (the
/// default) rejects anything the SAT competition format does not allow.
pub fn parse_dimacs(input: &[u8], options: ParseOptions) -> Result<ParsedCnf, ParseError> {
    let mut cur = Cursor { input, pos: 0, line: 1 };
    let mut header: Option<DimacsHeader> = None;
    let mut cnf = Cnf::new();
    let mut clause: Vec<Lit> = Vec::new();
    let mut warnings = Vec::new();
    let mut at_line_start = true;
    let mut max_var_warned = false;
    let mut noncanonical_warned = false;

    loop {
        cur.skip_blanks();
        let Some(b) = cur.peek() else { break };
        match b {
            b'\n' => {
                cur.pos += 1;
                cur.line += 1;
                at_line_start = true;
                continue;
            }
            b'c' if at_line_start => {
                cur.skip_line();
                continue;
            }
            b'p' if at_line_start => {
                if header.is_some() {
                    return Err(cur.error("duplicate header"));
                }
                if cnf.num_clauses() > 0 || !clause.is_empty() {
                    return Err(cur.error("header after clauses"));
                }
                let h = parse_header(&mut cur)?;
                cnf.ensure_vars(h.num_vars);
                header = Some(h);
            }
            b'%' if at_line_start && options.relaxed => {
                warnings.push(format!("line {}: '%' treated as end of input", cur.line));
                break;
            }
            b'-' | b'0'..=b'9' => {
                let Some(h) = header else {
                    return Err(cur.error("clause before 'p cnf' header"));
                };
                let (n, canonical) = cur.int()?;
                if !canonical {
                    if !options.relaxed {
                        return Err(
                            cur.error("literal with leading zeros or '-0' (ambiguous: C readers parse it as octal)")
                        );
                    }
                    if !noncanonical_warned {
                        warnings.push(format!(
                            "line {}: non-canonical number read as decimal; proof checkers may read it as octal, check proofs against a canonical serialisation",
                            cur.line
                        ));
                        noncanonical_warned = true;
                    }
                }
                if n == 0 {
                    cnf.add_clause(&clause);
                    clause.clear();
                } else {
                    let var = n.unsigned_abs();
                    if var > u64::from(Var::MAX_INDEX + 1) {
                        return Err(cur.error("variable out of range"));
                    }
                    if var > u64::from(h.num_vars) {
                        if !options.relaxed {
                            return Err(cur.error(format!("variable {var} exceeds declared maximum {}", h.num_vars)));
                        }
                        if !max_var_warned {
                            warnings.push(format!(
                                "line {}: variable {var} exceeds declared maximum {}",
                                cur.line, h.num_vars
                            ));
                            max_var_warned = true;
                        }
                    }
                    clause.push(Lit::from_dimacs(n as i32).expect("nonzero, in range"));
                }
            }
            other => return Err(cur.error(format!("unexpected character {:?}", other as char))),
        }
        at_line_start = false;
    }

    let Some(header) = header else {
        return Err(cur.error("missing 'p cnf' header"));
    };
    if !clause.is_empty() {
        if !options.relaxed {
            return Err(cur.error("last clause is not terminated by 0"));
        }
        warnings.push("last clause not terminated by 0; accepted".into());
        cnf.add_clause(&clause);
    }
    if cnf.num_clauses() != header.num_clauses {
        let message = format!("header declares {} clauses, found {}", header.num_clauses, cnf.num_clauses());
        if !options.relaxed {
            return Err(cur.error(message));
        }
        warnings.push(message);
    }
    Ok(ParsedCnf { cnf, header, warnings })
}

pub fn write_dimacs(mut w: impl Write, cnf: &Cnf) -> io::Result<()> {
    writeln!(w, "p cnf {} {}", cnf.num_vars(), cnf.num_clauses())?;
    for clause in cnf.clauses() {
        for lit in clause {
            write!(w, "{lit} ")?;
        }
        writeln!(w, "0")?;
    }
    Ok(())
}

/// Writes the `s` line and, for SAT, `v` lines covering variables `1..=num_vars`.
pub fn write_solution(mut w: impl Write, status: Status, model: Option<&Model>, num_vars: u32) -> io::Result<()> {
    writeln!(w, "s {}", status.competition_name())?;
    if let (Status::Sat, Some(model)) = (status, model) {
        let mut line = String::from("v");
        for lit in model.dimacs_lits(num_vars).chain(std::iter::once(0)) {
            let token = lit.to_string();
            if line.len() + 1 + token.len() > 78 {
                writeln!(w, "{line}")?;
                line.clear();
                line.push('v');
            }
            line.push(' ');
            line.push_str(&token);
        }
        writeln!(w, "{line}")?;
    }
    Ok(())
}

/// What a solver printed, per the competition output format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SolverOutput {
    pub status: Option<Status>,
    pub model: Option<Model>,
}

/// Parses `s` and `v` lines from solver stdout; other lines are ignored.
///
/// Errors on contradictory output: several `s` lines, an unknown status,
/// malformed or conflicting `v` literals, or `v` lines without SAT status.
pub fn parse_solver_output(stdout: &str) -> Result<SolverOutput, String> {
    parse_solver_output_bounded(stdout, u32::MAX)
}

/// Parses solver output while rejecting model variables outside the input formula.
pub fn parse_solver_output_bounded(stdout: &str, num_vars: u32) -> Result<SolverOutput, String> {
    let mut status = None;
    let mut model: Option<Model> = None;
    let mut terminated = false;
    for line in stdout.lines() {
        let mut words = line.split_ascii_whitespace();
        match words.next() {
            Some("s") => {
                if status.is_some() {
                    return Err("multiple 's' lines".into());
                }
                let rest: Vec<&str> = words.collect();
                status = Some(match rest.as_slice() {
                    ["SATISFIABLE"] => Status::Sat,
                    ["UNSATISFIABLE"] => Status::Unsat,
                    ["UNKNOWN"] => Status::Unknown,
                    _ => return Err(format!("unrecognised status line {line:?}")),
                });
            }
            Some("v") => {
                if terminated {
                    return Err("'v' literals after terminating 0".into());
                }
                let m = model.get_or_insert_with(Model::default);
                for word in words {
                    let n: i32 = word.parse().map_err(|_| format!("bad model literal {word:?}"))?;
                    if n == 0 {
                        terminated = true;
                        continue;
                    }
                    if terminated {
                        return Err("'v' literals after terminating 0".into());
                    }
                    let lit = Lit::from_dimacs(n).ok_or_else(|| format!("bad model literal {word:?}"))?;
                    if lit.var().index() >= num_vars as usize {
                        return Err(format!("model variable {} exceeds instance variable count {num_vars}", lit.var()));
                    }
                    if !m.assign(lit) {
                        return Err(format!("model assigns both polarities of variable {}", lit.var()));
                    }
                }
            }
            _ => {}
        }
    }
    if model.is_some() && status != Some(Status::Sat) {
        return Err("'v' lines without 's SATISFIABLE'".into());
    }
    if model.is_some() && !terminated {
        return Err("model not terminated by 0".into());
    }
    Ok(SolverOutput { status, model })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strict(s: &str) -> Result<ParsedCnf, ParseError> {
        parse_dimacs(s.as_bytes(), ParseOptions::default())
    }

    fn relaxed(s: &str) -> Result<ParsedCnf, ParseError> {
        parse_dimacs(s.as_bytes(), ParseOptions { relaxed: true })
    }

    #[test]
    fn parses_comments_multiline_clauses_and_empty_clause() {
        let p = strict("c hello\np cnf 3 3\n1 -2\n 3 0 c not a comment? no: c starts a line only\n").unwrap_err();
        assert!(p.message.contains("unexpected character"), "{p}");

        let p = strict("c hello\np cnf 3 3\n1 -2\n 3 0\nc mid\n-1 0 0\n").unwrap();
        assert_eq!(p.cnf.num_clauses(), 3);
        assert_eq!(p.cnf.clause(0).iter().map(|l| l.to_dimacs()).collect::<Vec<_>>(), [1, -2, 3]);
        assert_eq!(p.cnf.clause(2), &[]);
        assert_eq!(p.cnf.num_vars(), 3);
    }

    #[test]
    fn keeps_declared_unused_variables() {
        let p = strict("p cnf 10 1\n1 0\n").unwrap();
        assert_eq!(p.cnf.num_vars(), 10);
    }

    #[test]
    fn strict_rejections_and_relaxed_acceptance() {
        for bad in [
            "1 0\n",
            "p cnf 2 1\n3 0\n",
            "p cnf 2 2\n1 0\n",
            "p cnf 2 1\n1 2\n",
            "p cnf 2 1\n1 0\n%\n0\n",
            "p cnf 2 1\np cnf 2 1\n1 0\n",
            "p cnf 2 1\n1x 0\n",
            "p dnf 2 1\n1 0\n",
            // Found in review: C readers (drat-trim) parse leading zeros as octal.
            "p cnf 10 1\n010 0\n",
            "p cnf 2 1\n1 -0 0\n",
            "p cnf 02 1\n1 0\n",
            "pcnf 2 1\n1 0\n",
        ] {
            assert!(strict(bad).is_err(), "strict accepted {bad:?}");
        }
        let p = relaxed("p cnf 2 1\n3 0\n1 2").unwrap();
        assert_eq!(p.cnf.num_clauses(), 2);
        assert_eq!(p.cnf.num_vars(), 3);
        assert_eq!(p.warnings.len(), 3);
        let p = relaxed("p cnf 2 1\n1 2 0\n%\n0\n").unwrap();
        assert_eq!(p.cnf.num_clauses(), 1);
        assert!(relaxed("1 0\n").is_err());
    }

    #[test]
    fn solution_round_trip() {
        let model = Model::from_values((0..40).map(|i| i % 3 == 0));
        let mut out = Vec::new();
        write_solution(&mut out, Status::Sat, Some(&model), 40).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.lines().all(|l| l.len() <= 78));
        let parsed = parse_solver_output(&text).unwrap();
        assert_eq!(parsed.status, Some(Status::Sat));
        assert_eq!(parsed.model.unwrap(), model);
    }

    #[test]
    fn rejects_contradictory_output() {
        assert!(parse_solver_output("s SATISFIABLE\ns UNSATISFIABLE\n").is_err());
        assert!(parse_solver_output("s SATISFIABLE\nv 1 -1 0\n").is_err());
        assert!(parse_solver_output("s UNSATISFIABLE\nv 1 0\n").is_err());
        assert!(parse_solver_output("s SATISFIABLE\nv 1 2\n").is_err());
        assert_eq!(parse_solver_output("c x\ns UNKNOWN\n").unwrap().status, Some(Status::Unknown));
        assert!(parse_solver_output_bounded("s SATISFIABLE\nv 2000000000 0\n", 2).is_err());
    }
}
