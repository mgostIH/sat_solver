//! `sat-solver smt`: run an SMT-LIB2 script with the word-level solver.
//!
//! Responses go to stdout as the script asks for them. The exit status is 0 when the
//! script ran to completion (whatever its answers), 1 on a parse, sort or I/O error.

use clap::Parser;
use sat_smt::Config;
use sat_smt::smtlib::Driver;
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser, Debug)]
#[command(name = "sat-solver smt", about = "Solve an SMT-LIB2 script (QF_AUFBV and sub-logics) with sat-smt")]
struct SmtArgs {
    /// SMT-LIB2 script; `-` or absent reads stdin.
    input: Option<PathBuf>,
    /// Deterministic work limit per check-sat (CDCL ticks plus gate work); `unknown` when reached.
    #[arg(long)]
    tick_limit: Option<u64>,
    /// Largest input-domain product the exhaustive word evaluator may search (0 disables it).
    #[arg(long, default_value_t = 65_536)]
    exhaustive_limit: u128,
    /// Propagation-based SAT probe steps per check-sat (0 disables it).
    #[arg(long, default_value_t = Config::default().prop_steps)]
    prop_steps: u64,
    /// Theory refinement rounds per check-sat.
    #[arg(long, default_value_t = 10_000)]
    max_refinements: u64,
    /// Print solver statistics to stderr at the end.
    #[arg(long)]
    stats: bool,
}

pub fn main(args: impl Iterator<Item = OsString>) -> ExitCode {
    let args = SmtArgs::parse_from(args);
    let mut script = String::new();
    let read = match args.input.as_deref() {
        None => io::stdin().read_to_string(&mut script),
        Some(p) if p.as_os_str() == "-" => io::stdin().read_to_string(&mut script),
        Some(p) => std::fs::File::open(p).and_then(|mut f| f.read_to_string(&mut script)),
    };
    if let Err(e) = read {
        eprintln!("sat-solver smt: reading input: {e}");
        return ExitCode::from(1);
    }
    let config = Config {
        tick_limit: args.tick_limit,
        exhaustive_limit: args.exhaustive_limit,
        prop_steps: args.prop_steps,
        max_refinements: args.max_refinements,
        ..Config::default()
    };
    let mut driver = Driver::new(config);
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let result = driver.run(&script, &mut out);
    let _ = out.flush();
    if args.stats {
        eprintln!("c {:?}", driver.solver().stats());
        eprintln!("c terms {}", driver.solver().terms().len());
    }
    match result {
        Ok(_) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("sat-solver smt: {e}");
            ExitCode::from(1)
        }
    }
}
