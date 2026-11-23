//! Writes a renamed and permuted copy of a DIMACS instance to stdout.
//!
//! Usage: `sat-scramble <input.cnf> [seed=1] [flip=0]`
//!
//! Variables are renamed by a random permutation and clause and literal order
//! are shuffled. With `flip=1` every variable's polarity is also flipped at
//! random. The result is satisfiable iff the input is; a model of the copy is
//! not a model of the input. The first comment line records the command.

use sat_testkit::Rng;
use sat_testkit::transform::{scramble, scramble_keeping_polarity};
use sat_types::dimacs::{ParseOptions, parse_dimacs, write_dimacs};
use std::ffi::OsString;
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("sat-scramble: {message}");
            ExitCode::from(1)
        }
    }
}

fn run(args: &[OsString]) -> Result<(), String> {
    let (path, rest) = args.split_first().ok_or("usage: sat-scramble <input.cnf> [seed=1] [flip=0]")?;
    let path = Path::new(path);
    let mut seed: u64 = 1;
    let mut flip = false;
    for arg in rest {
        let arg = arg.to_str().ok_or_else(|| format!("unknown argument {arg:?}"))?;
        match arg.split_once('=') {
            Some(("seed", value)) => seed = value.parse().map_err(|_| format!("bad seed: {value:?}"))?,
            Some(("flip", "0")) => flip = false,
            Some(("flip", "1")) => flip = true,
            _ => return Err(format!("unknown argument {arg:?}")),
        }
    }
    let input = std::fs::read(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    let parsed = parse_dimacs(&input, ParseOptions { relaxed: true }).map_err(|e| format!("parse error: {e}"))?;
    for warning in &parsed.warnings {
        eprintln!("sat-scramble: warning: {warning}");
    }
    let mut rng = Rng::new(seed);
    let (cnf, _) =
        if flip { scramble(&mut rng, &parsed.cnf) } else { scramble_keeping_polarity(&mut rng, &parsed.cnf) };
    let mut out = BufWriter::new(io::stdout().lock());
    // `{:?}` escapes control characters, so the provenance stays on one comment line.
    writeln!(out, "c sat-scramble {:?} seed={seed} flip={}", path.display().to_string(), u8::from(flip))
        .map_err(|e| e.to_string())?;
    write_dimacs(&mut out, &cnf).map_err(|e| e.to_string())?;
    out.flush().map_err(|e| e.to_string())
}
