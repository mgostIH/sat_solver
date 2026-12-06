//! Fresh SMT-LIB sessions in a single process for `tools/bench-smt.py`.
#![forbid(unsafe_code)]

use clap::Parser;
use sat_smt::{
    Config, SolveResult,
    smtlib::{Driver, Flow, parse},
};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{self, Write};
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Parser)]
struct Args {
    #[arg(long)]
    repeats: NonZeroUsize,
    #[arg(long)]
    tick_limit: u64,
    #[arg(required = true)]
    queries: Vec<PathBuf>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Work {
    verdict: &'static str,
    conflicts: u64,
    decisions: u64,
    cdcl_ticks: u64,
    gates: u64,
    ticks: u64,
    exhaustive_points: u128,
    prop_steps: u64,
    refinements: u64,
}

fn sample(config: &Config, script: &str, responses: &mut Vec<u8>) -> Result<(u128, Work), String> {
    responses.clear();
    let start = Instant::now();
    let mut driver = Driver::new(config.clone());
    let mut check = None;
    for command in parse(script)? {
        let flow = driver.command(&command, responses)?;
        if let Some(result) = driver.results.pop() {
            if check.is_some() {
                return Err("expected one SMT-LIB check per obligation".into());
            }
            let verdict = match result {
                SolveResult::Sat(_) => "sat",
                SolveResult::Unsat(_) => "unsat",
                SolveResult::Unknown(_) => "unknown",
            };
            check = Some((verdict, driver.solver().stats().clone()));
        }
        if flow == Flow::Exit {
            break;
        }
    }
    let elapsed = start.elapsed().as_nanos();
    let (verdict, stats) = check.ok_or("expected one SMT-LIB check per obligation")?;
    let work = Work {
        verdict,
        conflicts: stats.conflicts,
        decisions: stats.decisions,
        cdcl_ticks: stats.cdcl_ticks,
        gates: stats.gates,
        ticks: stats.cdcl_ticks.saturating_add(stats.gates.saturating_mul(4)),
        exhaustive_points: stats.exhaustive_points,
        prop_steps: stats.prop_steps,
        refinements: stats.refinements,
    };
    Ok((elapsed, work))
}

fn measure(config: &Config, script: &str, repeats: usize) -> Result<Value, String> {
    let mut responses = Vec::new();
    let (_, result) = sample(config, script, &mut responses)?; // untimed warmup
    let mut elapsed = Vec::with_capacity(repeats);
    for _ in 0..repeats {
        let (ns, next) = sample(config, script, &mut responses)?;
        if next != result {
            return Err(format!("non-deterministic solver work: {result:?} vs {next:?}"));
        }
        elapsed.push(ns);
    }
    Ok(json!({
        "obligation_sha256": format!("{:x}", Sha256::digest(script.as_bytes())),
        "time_ns": elapsed,
        "result": result,
    }))
}

fn main() -> Result<(), String> {
    let args = Args::parse();
    let config = Config { tick_limit: Some(args.tick_limit), ..Config::default() };
    let mut out = io::BufWriter::new(io::stdout().lock());
    for path in args.queries {
        let script = std::fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        let row =
            measure(&config, &script, args.repeats.get()).map_err(|error| format!("{}: {error}", path.display()))?;
        writeln!(out, "{row}").map_err(|error| error.to_string())?;
    }
    out.flush().map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warm_repeats_report_fingerprint_and_cdcl_work() -> Result<(), String> {
        let config = Config { exhaustive_limit: 0, prop_steps: 0, ..Config::default() };
        let script = "(set-logic QF_BV) (declare-const x (_ BitVec 16)) (declare-const y (_ BitVec 16))
                      (assert (bvult x y)) (check-sat)";
        let row = measure(&config, script, 2)?;
        assert_eq!(row["time_ns"].as_array().map(Vec::len), Some(2));
        assert_eq!(row["result"]["verdict"], "sat");
        assert!(row["result"]["decisions"].as_u64().unwrap() > 0);
        assert!(row["result"]["cdcl_ticks"].as_u64().unwrap() > 0);
        assert_ne!(row["obligation_sha256"], measure(&config, &format!("{script}\n"), 1)?["obligation_sha256"]);
        assert_eq!(row["result"], measure(&config, &format!("{script} (reset)"), 1)?["result"]);
        Ok(())
    }

    #[test]
    fn rejects_missing_or_multiple_checks() {
        let config = Config::default();
        assert!(measure(&config, "(set-logic QF_BV)", 1).is_err());
        assert!(measure(&config, "(check-sat) (check-sat)", 1).is_err());
        assert!(measure(&config, "(check-sat) (reset) (check-sat)", 1).is_err());
    }
}
