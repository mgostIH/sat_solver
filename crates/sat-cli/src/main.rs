//! `sat-solver`: SAT-competition style front end.
//!
//! Reads DIMACS CNF, prints `c` comment lines, one `s` line and `v` model lines,
//! and exits with 10 (SAT), 20 (UNSAT), 0 (UNKNOWN) or 1 (error). Every model is
//! checked against the parsed input formula before it is printed; a failing
//! check is reported as an internal error, never as an answer.
//!
//! `sat-solver smt [FILE]` instead runs an SMT-LIB2 script (`QF_AUFBV` and its
//! sub-logics) with the word-level solver `sat-smt`; see `sat-solver smt --help`.
//!
//! On Linux with glibc the process restarts itself once with
//! `GLIBC_TUNABLES=glibc.malloc.hugetlb=1`, so that `malloc` asks for transparent huge pages
//! (module `huge_pages`). `--no-huge-pages` asks for none; without the flag an assignment of
//! the tunable in the environment is kept.

mod huge_pages;
mod smt;

use clap::{Parser, ValueEnum};
use sat_cdcl::{Config, CutSweep, ModePolicy, ProofFormat, RestartPolicy, Solver, TargetPhases};
use sat_types::dimacs::{ParseOptions, parse_dimacs, write_dimacs, write_solution};
use sat_types::{Status, check_model};
use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Copy, Clone, Debug, ValueEnum)]
enum Restart {
    Glucose,
    Luby,
    Never,
}

#[derive(Copy, Clone, Debug, ValueEnum)]
enum Mode {
    Focused,
    Stable,
    Switch,
}

#[derive(Copy, Clone, Debug, ValueEnum)]
enum Target {
    Off,
    Stable,
    Always,
}

#[derive(Copy, Clone, Debug, ValueEnum)]
enum Cuts {
    Off,
    Always,
    Auto,
}

#[derive(Copy, Clone, Debug, ValueEnum)]
enum ProofKind {
    Binary,
    Text,
}

#[derive(Parser, Debug)]
#[command(name = "sat-solver", version, about = "Baseline CDCL SAT solver (DIMACS in, competition format out)")]
struct Args {
    /// DIMACS CNF input; `-` or absent reads stdin.
    input: Option<PathBuf>,
    /// Write a DRAT proof to this file.
    proof: Option<PathBuf>,
    /// Write the root-preprocessed formula as DIMACS and exit without search.
    #[arg(long)]
    write_simplified: Option<PathBuf>,
    #[arg(long, value_enum, default_value_t = ProofKind::Binary)]
    proof_format: ProofKind,
    /// Accept common DIMACS deviations (header mismatch, SATLIB '%' marker).
    #[arg(long)]
    relaxed: bool,
    /// Wall-clock limit in seconds; prints `s UNKNOWN` when reached.
    #[arg(long)]
    time_limit: Option<f64>,
    /// Cumulative deterministic work limit. Checked between atomic operations;
    /// overshoot depends on formula size (not a fixed number of ticks).
    #[arg(long)]
    tick_limit: Option<u64>,
    /// Conflict limit; prints `s UNKNOWN` when reached.
    #[arg(long)]
    conflicts: Option<u64>,
    /// Start from the plain engine (`Config::baseline`): every technique promoted after
    /// 2026-11-22 is off unless its flag is given.
    #[arg(long)]
    baseline: bool,
    /// Disable the bounded trivial-assignment pre-search.
    #[arg(long)]
    no_lucky: bool,
    /// Enable Kissat-style focused random-decision sequences.
    #[arg(long)]
    randec: bool,
    /// Eagerly subsume recent learned clauses (default).
    #[arg(long, conflicts_with = "no_eager_subsume")]
    eager_subsume: bool,
    /// Disable eager subsumption of recent learned clauses.
    #[arg(long)]
    no_eager_subsume: bool,
    /// Focused-mode restart policy when Kissat restarts are off. Giving it turns them off.
    #[arg(long, value_enum)]
    restart: Option<Restart>,
    /// Use Kissat's focused restart trigger and decision-trail reuse (default).
    #[arg(long, conflicts_with_all = ["no_kissat_restarts", "restart"])]
    kissat_restarts: bool,
    /// Disable Kissat's focused restarts; `--restart` (default glucose) applies instead.
    #[arg(long)]
    no_kissat_restarts: bool,
    /// Conflicts per Luby unit.
    #[arg(long, default_value_t = 100)]
    luby_unit: u64,
    /// Search mode policy.
    #[arg(long, value_enum, default_value_t = Mode::Switch)]
    mode: Mode,
    /// Use move-to-front branching in focused mode (default).
    #[arg(long, conflicts_with = "no_focused_vmtf")]
    focused_vmtf: bool,
    /// Branch on activity scores in focused mode too.
    #[arg(long)]
    no_focused_vmtf: bool,
    /// Bump reason-side variables during conflict analysis (default).
    #[arg(long, conflicts_with = "no_bump_reasons")]
    bump_reasons: bool,
    /// Disable reason-side bumping.
    #[arg(long)]
    no_bump_reasons: bool,
    /// Initial conflict budget for switching modes.
    #[arg(long, default_value_t = 1000)]
    mode_init: u64,
    /// When to use target phases.
    #[arg(long, value_enum, default_value_t = Target::Stable)]
    target_phases: Target,
    /// Conflicts per stable-mode restart unit.
    #[arg(long, default_value_t = 1024)]
    stable_restart_unit: u64,
    /// Rephase interval in conflicts; 0 disables rephasing.
    #[arg(long, default_value_t = 1000)]
    rephase_int: u64,
    /// Experimental: rephase and record best phases in stable mode only.
    #[arg(long)]
    rephase_stable_only: bool,
    /// Experimental: constant decision phases in two of every eight focused intervals.
    #[arg(long)]
    focused_phase_cycle: bool,
    /// Experimental: start the walk from decision phases and import only improvements.
    #[arg(long)]
    walk_from_decision_phases: bool,
    /// Disable local search during rephasing.
    #[arg(long)]
    no_walk: bool,
    /// Minimum local-search effort.
    #[arg(long, default_value_t = 1000)]
    walk_min_effort: u64,
    /// Local-search effort as permille of search ticks.
    #[arg(long, default_value_t = 50)]
    walk_effort_permille: u64,
    /// Disable backward subsumption and strengthening.
    #[arg(long)]
    no_subsume: bool,
    /// Conflict interval between inprocessing rounds (0 disables inprocessing).
    #[arg(long, default_value_t = 10_000)]
    inprocess_int: u64,
    /// Minimum occurrence-list visits per subsumption round.
    #[arg(long, default_value_t = 10_000)]
    subsume_min_effort: u64,
    /// Subsumption effort as permille of search ticks.
    #[arg(long, default_value_t = 20)]
    subsume_effort_permille: u64,
    /// Enable structured bounded variable addition (default).
    #[arg(long, conflicts_with = "no_factor")]
    factor: bool,
    /// Disable structured bounded variable addition.
    #[arg(long)]
    no_factor: bool,
    /// Enable failed-literal probing (default).
    #[arg(long, conflicts_with = "no_probe")]
    probe: bool,
    /// Disable failed-literal probing.
    #[arg(long)]
    no_probe: bool,
    /// Initial probing interval in conflicts; zero disables later rounds.
    #[arg(long, default_value_t = 2000)]
    probe_int: u64,
    /// Minimum propagation-tick budget per probing round.
    #[arg(long, default_value_t = 1000)]
    probe_min_effort: u64,
    /// Probing effort in permille of search ticks.
    #[arg(long, default_value_t = 100)]
    probe_effort_permille: u64,
    /// Enable equivalent-literal substitution (default).
    #[arg(long, conflicts_with = "no_substitute")]
    substitute: bool,
    /// Disable equivalent-literal substitution.
    #[arg(long)]
    no_substitute: bool,
    /// Enable gate congruence closure (default).
    #[arg(long, conflicts_with = "no_congruence")]
    congruence: bool,
    /// Disable gate congruence closure and the automatic cut pass.
    #[arg(long)]
    no_congruence: bool,
    /// Sweep narrow AND cuts at root (implies gate congruence; default: auto, off with --baseline).
    #[arg(long, value_enum)]
    cut_sweep: Option<Cuts>,
    /// Enable experimental semantic SAT sweeping.
    #[arg(long)]
    sweep: bool,
    /// Record sweeping progress at each round.
    #[arg(long)]
    sweep_trace: bool,
    /// Initial sweeping interval in conflicts; zero disables later rounds.
    #[arg(long, default_value_t = 100)]
    sweep_int: u64,
    /// Minimum sweeping budget in ticks.
    #[arg(long, default_value_t = 1_000_000)]
    sweep_min_effort: u64,
    /// Sweeping effort in permille of search ticks.
    #[arg(long, default_value_t = 100)]
    sweep_effort_permille: u64,
    /// Initial maximum environment depth.
    #[arg(long, default_value_t = 2)]
    sweep_depth: usize,
    /// Initial maximum environment variables.
    #[arg(long, default_value_t = 256)]
    sweep_vars: usize,
    /// Initial maximum environment clauses.
    #[arg(long, default_value_t = 1024)]
    sweep_clauses: usize,
    /// Conflict limit per sweeping query.
    #[arg(long, default_value_t = 1000)]
    sweep_query_conflicts: u64,
    /// Keep the sweeping mini-solver's decision phases fixed instead of redrawing them per query.
    #[arg(long)]
    sweep_fixed_phases: bool,
    /// Enable bounded variable elimination (default).
    #[arg(long, conflicts_with = "no_eliminate")]
    eliminate: bool,
    /// Disable bounded variable elimination.
    #[arg(long)]
    no_eliminate: bool,
    /// Disable learnt-clause vivification.
    #[arg(long)]
    no_vivify: bool,
    /// Resume long-clause watch replacement scans at their saved positions.
    #[arg(long)]
    watch_saved_position: bool,
    /// Experimental: retain a falsified watch when its replacement is already satisfied.
    #[arg(long)]
    retain_satisfied_watch: bool,
    #[arg(long, default_value_t = 0.0)]
    random_freq: f64,
    /// Value tried first for a variable that has no saved phase yet.
    #[arg(long, action = clap::ArgAction::Set)]
    initial_phase: Option<bool>,
    #[arg(long, default_value_t = 0)]
    seed: u64,
    #[arg(long)]
    no_minimize: bool,
    /// Resolve short learnt clauses with binaries on their asserting literal.
    #[arg(long)]
    binary_minimize: bool,
    /// Enable block-UIP learnt-clause shrinking.
    #[arg(long, conflicts_with = "no_shrink")]
    shrink: bool,
    /// Disable block-UIP learnt-clause shrinking.
    #[arg(long)]
    no_shrink: bool,
    /// Permanently retain learnt clauses up to this LBD.
    #[arg(long)]
    tier1: Option<u32>,
    /// Give recently used learnt clauses up to this LBD longer protection.
    #[arg(long)]
    tier2: Option<u32>,
    /// Conflicts before the first learnt-clause reduction.
    #[arg(long)]
    reduce_first: Option<u64>,
    /// Kissat's use counter for learnt-clause reduction (tier 1 kept only while used).
    #[arg(long)]
    reduce_kissat_used: bool,
    /// Kissat's reduction interval (1000 conflicts times the square root of the reductions).
    #[arg(long)]
    reduce_sqrt_interval: bool,
    /// Kissat's removed fraction per reduction (50% growing towards 90%).
    #[arg(long)]
    reduce_fraction_growth: bool,
    /// All three kissat reduction rules above (default).
    #[arg(long, conflicts_with = "no_reduce_kissat")]
    reduce_kissat: bool,
    /// Our older reduction rules: tier 1 kept forever, first reduction at 2,000 conflicts and
    /// gaps growing by 300, half of the candidates removed.
    #[arg(long)]
    no_reduce_kissat: bool,
    /// Do not print the model (`v` lines).
    #[arg(short = 'n', long)]
    no_model: bool,
    /// Suppress `c` statistics lines.
    #[arg(short, long)]
    quiet: bool,
    /// Do not ask glibc's `malloc` for transparent huge pages. By default the solver restarts
    /// itself once with `GLIBC_TUNABLES=glibc.malloc.hugetlb=1` unless the environment assigns
    /// the tunable; with this flag it restarts with 0 unless the environment says 0. The
    /// statistics report the request (`malloc_hugetlb`).
    #[arg(long)]
    no_huge_pages: bool,
}

fn main() -> ExitCode {
    if std::env::args_os().nth(1).is_some_and(|a| a == "smt") {
        return smt::main(std::env::args_os().skip(1));
    }
    let args = Args::parse();
    huge_pages::restart(args.no_huge_pages);
    match run(&args) {
        Ok(status) => ExitCode::from(status.exit_code() as u8),
        Err(message) => {
            eprintln!("sat-solver: {message}");
            ExitCode::from(1)
        }
    }
}

/// A feature is on if asked for or on in the base configuration, unless switched off.
fn switch(on: bool, off: bool, base: bool) -> bool {
    !off && (on || base)
}

fn config(args: &Args) -> Config {
    let defaults = if args.baseline { Config::baseline() } else { Config::default() };
    // An explicit focused restart policy would be ignored while Kissat restarts are on.
    let kissat_restarts_base = defaults.kissat_restarts && args.restart.is_none();
    Config {
        lucky: defaults.lucky && !args.no_lucky,
        randec: args.randec,
        restart: match args.restart.unwrap_or(Restart::Glucose) {
            Restart::Glucose => RestartPolicy::glucose(),
            Restart::Luby => RestartPolicy::Luby { unit: args.luby_unit },
            Restart::Never => RestartPolicy::Never,
        },
        mode: match args.mode {
            Mode::Focused => ModePolicy::Focused,
            Mode::Stable => ModePolicy::Stable,
            Mode::Switch => ModePolicy::Switch { mode_init: args.mode_init },
        },
        focused_vmtf: switch(args.focused_vmtf, args.no_focused_vmtf, defaults.focused_vmtf),
        bump_reasons: switch(args.bump_reasons, args.no_bump_reasons, defaults.bump_reasons),
        kissat_restarts: switch(args.kissat_restarts, args.no_kissat_restarts, kissat_restarts_base),
        target_phases: match args.target_phases {
            Target::Off => TargetPhases::Off,
            Target::Stable => TargetPhases::Stable,
            Target::Always => TargetPhases::Always,
        },
        stable_restart_unit: args.stable_restart_unit,
        rephase_int: args.rephase_int,
        rephase_stable_only: args.rephase_stable_only,
        focused_phase_cycle: args.focused_phase_cycle,
        walk_from_decision_phases: args.walk_from_decision_phases,
        walk_enabled: !args.no_walk,
        walk_min_effort: args.walk_min_effort,
        walk_effort_permille: args.walk_effort_permille,
        subsume: !args.no_subsume,
        eager_subsume: switch(args.eager_subsume, args.no_eager_subsume, defaults.eager_subsume),
        inprocess_int: args.inprocess_int,
        subsume_min_effort: args.subsume_min_effort,
        subsume_effort_permille: args.subsume_effort_permille,
        factor: switch(args.factor, args.no_factor, defaults.factor),
        probe: switch(args.probe, args.no_probe, defaults.probe),
        probe_int: args.probe_int,
        probe_min_effort: args.probe_min_effort,
        probe_effort_permille: args.probe_effort_permille,
        substitute: switch(args.substitute, args.no_substitute, defaults.substitute),
        congruence: switch(args.congruence, args.no_congruence, defaults.congruence),
        cut_sweep: match args.cut_sweep {
            Some(Cuts::Off) => CutSweep::Off,
            Some(Cuts::Always) => CutSweep::Always,
            Some(Cuts::Auto) => CutSweep::Auto,
            None if args.no_congruence => CutSweep::Off,
            None => defaults.cut_sweep,
        },
        sweep: args.sweep,
        sweep_trace: args.sweep_trace,
        sweep_int: args.sweep_int,
        sweep_min_effort: args.sweep_min_effort,
        sweep_effort_permille: args.sweep_effort_permille,
        sweep_depth: args.sweep_depth,
        sweep_vars: args.sweep_vars,
        sweep_clauses: args.sweep_clauses,
        sweep_query_conflicts: args.sweep_query_conflicts,
        sweep_random_phases: !args.sweep_fixed_phases,
        eliminate: switch(args.eliminate, args.no_eliminate, defaults.eliminate),
        vivify_int: if args.no_vivify { 0 } else { defaults.vivify_int },
        watch_saved_position: args.watch_saved_position,
        retain_satisfied_watch: args.retain_satisfied_watch,
        random_var_freq: args.random_freq,
        initial_phase: args.initial_phase.unwrap_or(defaults.initial_phase),
        seed: args.seed,
        minimize: !args.no_minimize,
        binary_minimize: args.binary_minimize,
        shrink: switch(args.shrink, args.no_shrink, defaults.shrink),
        tier1: args.tier1.unwrap_or(defaults.tier1),
        tier2: args.tier2.unwrap_or(defaults.tier2),
        reduce_first: args.reduce_first.unwrap_or(defaults.reduce_first),
        reduce_kissat_used: !args.no_reduce_kissat
            && (defaults.reduce_kissat_used || args.reduce_kissat || args.reduce_kissat_used),
        reduce_sqrt_interval: !args.no_reduce_kissat
            && (defaults.reduce_sqrt_interval || args.reduce_kissat || args.reduce_sqrt_interval),
        reduce_fraction_growth: !args.no_reduce_kissat
            && (defaults.reduce_fraction_growth || args.reduce_kissat || args.reduce_fraction_growth),
        ..defaults
    }
}

/// Checks arguments before anything is read or written (the proof file is truncated on creation).
fn validate(args: &Args, start: Instant) -> Result<(Config, Option<Instant>), String> {
    let config = config(args);
    if args.no_congruence && config.cut_sweep != CutSweep::Off {
        return Err("--cut-sweep always/auto requires gate congruence".into());
    }
    config.validate()?;
    let deadline = match args.time_limit {
        None => None,
        Some(s) => {
            let limit =
                Duration::try_from_secs_f64(s).map_err(|_| format!("--time-limit must be finite and >= 0, got {s}"))?;
            Some(start.checked_add(limit).ok_or_else(|| format!("--time-limit {s} is too large"))?)
        }
    };
    if let Some(path) = &args.write_simplified {
        if args.proof.is_some() {
            return Err("--write-simplified cannot be combined with a proof file".into());
        }
        let input = match args.input.as_deref() {
            None => Path::new("/dev/stdin"),
            Some(p) if p.as_os_str() == "-" => Path::new("/dev/stdin"),
            Some(p) => p,
        };
        if input == path || same_file(input, path) {
            return Err(format!("simplified path {} is the input file", path.display()));
        }
    }
    if let Some(proof) = &args.proof {
        // Reading stdin: compare against the file actually redirected to it.
        let input = match args.input.as_deref() {
            None => Path::new("/dev/stdin"),
            Some(p) if p.as_os_str() == "-" => Path::new("/dev/stdin"),
            Some(p) => p,
        };
        if same_file(input, proof) {
            return Err(format!("proof path {} is the input file", proof.display()));
        }
    }
    Ok((config, deadline))
}

/// Whether two paths name the same existing file (catches symlinks and hard links).
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(x), Ok(y)) => x.dev() == y.dev() && x.ino() == y.ino(),
        _ => false,
    }
}

fn run(args: &Args) -> Result<Status, String> {
    let start = Instant::now();
    let (config, deadline) = validate(args, start)?;
    let mut input = Vec::new();
    match args.input.as_deref() {
        None => io::stdin().read_to_end(&mut input),
        Some(p) if p.as_os_str() == "-" => io::stdin().read_to_end(&mut input),
        Some(p) => File::open(p).and_then(|mut f| f.read_to_end(&mut input)),
    }
    .map_err(|e| format!("reading input: {e}"))?;
    let parsed =
        parse_dimacs(&input, ParseOptions { relaxed: args.relaxed }).map_err(|e| format!("parse error: {e}"))?;
    drop(input);
    let cnf = parsed.cnf;

    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    let io_err = |e: io::Error| format!("writing output: {e}");
    let comment = !args.quiet;
    let mut warnings = parsed.warnings.clone();
    if args.proof.is_some() && !warnings.is_empty() {
        warnings.push(
            "relaxed input: check the proof against a canonical serialisation of the parsed formula (sat-bench does)"
                .into(),
        );
    }
    if comment {
        writeln!(out, "c sat-solver {}", env!("CARGO_PKG_VERSION")).map_err(io_err)?;
        writeln!(out, "c variables {} clauses {}", cnf.num_vars(), cnf.num_clauses()).map_err(io_err)?;
        for warning in &warnings {
            writeln!(out, "c warning: {warning}").map_err(io_err)?;
        }
        writeln!(out, "c parse_seconds {:.3}", start.elapsed().as_secs_f64()).map_err(io_err)?;
        out.flush().map_err(io_err)?;
    } else {
        // Quiet mode keeps stdout to the s/v lines but never hides warnings.
        for warning in &warnings {
            eprintln!("sat-solver: warning: {warning}");
        }
    }

    let mut solver = Solver::new(config);
    if let Some(path) = &args.proof {
        let file = File::create(path).map_err(|e| format!("creating proof file: {e}"))?;
        let format = match args.proof_format {
            ProofKind::Binary => ProofFormat::Binary,
            ProofKind::Text => ProofFormat::Text,
        };
        solver.set_proof(Box::new(file), format);
    }
    let stop = Arc::new(AtomicBool::new(false));
    {
        let stop = Arc::clone(&stop);
        ctrlc::set_handler(move || stop.store(true, Ordering::Relaxed)).map_err(|e| format!("signal handler: {e}"))?;
    }
    solver.set_terminate_flag(stop);
    solver.set_deadline(deadline);
    solver.set_conflict_limit(args.conflicts);
    solver.set_tick_limit(args.tick_limit);

    solver.add_cnf(&cnf);
    if let Some(path) = &args.write_simplified {
        let status = solver.preprocess();
        if status == Some(Status::Unknown) {
            return Err("preprocessing was interrupted; simplified formula not written".into());
        }
        let file = File::create(path).map_err(|e| format!("creating simplified formula: {e}"))?;
        let mut file = BufWriter::new(file);
        write_dimacs(&mut file, &solver.simplified_cnf()).map_err(|e| format!("writing simplified formula: {e}"))?;
        file.flush().map_err(|e| format!("writing simplified formula: {e}"))?;
        if comment {
            for line in solver.stats().to_string().lines() {
                writeln!(out, "c {line}").map_err(io_err)?;
            }
        }
        writeln!(out, "c work-ticks {}", solver.stats().work_ticks()).map_err(io_err)?;
        write_solution(&mut out, Status::Unknown, None, cnf.num_vars()).map_err(io_err)?;
        out.flush().map_err(io_err)?;
        return Ok(Status::Unknown);
    }
    let status = solver.solve();
    solver.finish_proof().map_err(|e| format!("writing proof: {e}"))?;

    let model = match status {
        Status::Sat => {
            let model = solver.model().ok_or("internal error: SAT without model")?;
            check_model(&cnf, &model).map_err(|e| format!("internal error: model check failed: {e}"))?;
            Some(model)
        }
        _ => None,
    };
    if comment {
        for line in solver.stats().to_string().lines() {
            writeln!(out, "c {line}").map_err(io_err)?;
        }
        writeln!(out, "c total_seconds {:.3}", start.elapsed().as_secs_f64()).map_err(io_err)?;
        writeln!(out, "c malloc_hugetlb {}", huge_pages::requested()).map_err(io_err)?;
    }
    writeln!(out, "c work-ticks {}", solver.stats().work_ticks()).map_err(io_err)?;
    let printed_model = if args.no_model { None } else { model.as_ref() };
    write_solution(&mut out, status, printed_model, cnf.num_vars()).map_err(io_err)?;
    out.flush().map_err(io_err)?;
    Ok(status)
}
