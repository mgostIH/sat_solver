//! ICNF stream grammar shared with scripts/ipasir-reference.c: after a `p inccnf`
//! header, space, tab, CR and LF separate signed i32 literals; `0` ends a
//! permanent clause, and `a` starts an assumption query ended by `0`. Records
//! can cross lines or share a line. Other ASCII control bytes are invalid.
//! Blank lines and lines beginning with `c` after trimming separators are ignored.

use sat_ipasir::{ipasir_add, ipasir_assume, ipasir_init, ipasir_release, ipasir_solve};
use std::io::{self, BufRead};
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("usage: ipasir-replay FILE.icnf")?;
    let input = io::BufReader::new(std::fs::File::open(path)?);
    let solver = ipasir_init();
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let mut query = 0;
        let mut clauses = 0usize;
        let mut assumptions = 0usize;
        let mut add_time = std::time::Duration::ZERO;
        let mut solve_time = std::time::Duration::ZERO;
        let mut assumption = false;
        let mut clause_pending = false;
        let mut header = false;
        for line in input.lines() {
            let line = line?;
            if line.bytes().any(|b| b < 32 && !matches!(b, b'\t' | b'\r' | b'\n')) {
                return Err("invalid control byte in ICNF input".into());
            }
            let line = line.trim_matches([' ', '\t', '\r', '\n']);
            if line.is_empty() || line.starts_with('c') {
                continue;
            }
            if !header {
                if line != "p inccnf" {
                    return Err("expected p inccnf header".into());
                }
                header = true;
                continue;
            }
            for token in line.split([' ', '\t', '\r', '\n']).filter(|token| !token.is_empty()) {
                if token == "a" {
                    if assumption || clause_pending {
                        return Err("assumption query inside an unfinished clause".into());
                    }
                    assumption = true;
                    continue;
                }
                let lit: i32 = token.parse()?;
                if lit == i32::MIN {
                    return Err("invalid literal".into());
                }
                // SAFETY: the handle remains live and exclusively owned until release.
                unsafe {
                    if assumption {
                        if lit == 0 {
                            query += 1;
                            let start = Instant::now();
                            let status = ipasir_solve(solver);
                            let elapsed = start.elapsed();
                            solve_time += elapsed;
                            println!("{query} {status} {:.9}", elapsed.as_secs_f64());
                            assumption = false;
                        } else {
                            assumptions += 1;
                            ipasir_assume(solver, lit);
                        }
                    } else {
                        let start = Instant::now();
                        ipasir_add(solver, lit);
                        add_time += start.elapsed();
                        clauses += usize::from(lit == 0);
                        clause_pending = lit != 0;
                    }
                }
            }
        }
        if !header || clause_pending || assumption {
            return Err("unterminated ICNF input".into());
        }
        eprintln!(
            "clauses={clauses} assumptions={assumptions} add_seconds={:.9} solve_seconds={:.9}",
            add_time.as_secs_f64(),
            solve_time.as_secs_f64()
        );
        Ok(())
    })();
    // SAFETY: this is the unique, live handle returned by `ipasir_init`.
    unsafe { ipasir_release(solver) };
    result
}
