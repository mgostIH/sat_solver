//! `sat-solver`: SAT-competition style front end.
//!
//! Reads DIMACS CNF, prints `c` comment lines, one `s` line and `v` model lines,
//! and exits with 10 (SAT), 20 (UNSAT), 0 (UNKNOWN) or 1 (error). Every model is
//! checked against the parsed input formula before it is printed; a failing
//! check is reported as an internal error, never as an answer.

use clap::{Parser, ValueEnum};
use sat_cdcl::{Config, ModePolicy, ProofFormat, RestartPolicy, Solver, TargetPhases};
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
    /// Eagerly subsume recent learned clauses.
    #[arg(long)]
    eager_subsume: bool,
    #[arg(long, value_enum, default_value_t = Restart::Glucose)]
    restart: Restart,
    /// Use Kissat's focused restart trigger and decision-trail reuse.
    #[arg(long)]
    kissat_restarts: bool,
    /// Conflicts per Luby unit.
    #[arg(long, default_value_t = 100)]
    luby_unit: u64,
    /// Search mode policy.
    #[arg(long, value_enum, default_value_t = Mode::Switch)]
    mode: Mode,
    /// Use move-to-front branching in focused mode.
    #[arg(long)]
    focused_vmtf: bool,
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
    /// Enable experimental structured bounded variable addition.
    #[arg(long)]
    factor: bool,
    /// Enable experimental failed-literal probing.
    #[arg(long)]
    probe: bool,
    /// Initial probing interval in conflicts; zero disables later rounds.
    #[arg(long, default_value_t = 2000)]
    probe_int: u64,
    /// Minimum propagation-tick budget per probing round.
    #[arg(long, default_value_t = 1000)]
    probe_min_effort: u64,
    /// Probing effort in permille of search ticks.
    #[arg(long, default_value_t = 100)]
    probe_effort_permille: u64,
    /// Enable experimental equivalent-literal substitution.
    #[arg(long)]
    substitute: bool,
    /// Enable experimental gate congruence closure.
    #[arg(long)]
    congruence: bool,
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
    /// Enable bounded variable elimination.
    #[arg(long)]
    eliminate: bool,
    /// Disable learnt-clause vivification.
    #[arg(long)]
    no_vivify: bool,
    /// Resume long-clause watch replacement scans at their saved positions.
    #[arg(long)]
    watch_saved_position: bool,
    #[arg(long, default_value_t = 0.0)]
    random_freq: f64,
    #[arg(long, default_value_t = 0)]
    seed: u64,
    #[arg(long)]
    no_minimize: bool,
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
    /// Do not print the model (`v` lines).
    #[arg(short = 'n', long)]
    no_model: bool,
    /// Suppress `c` statistics lines.
    #[arg(short, long)]
    quiet: bool,
}

fn main() -> ExitCode {
    let args = Args::parse();
    match run(&args) {
        Ok(status) => ExitCode::from(status.exit_code() as u8),
        Err(message) => {
            eprintln!("sat-solver: {message}");
            ExitCode::from(1)
        }
    }
}

fn config(args: &Args) -> Config {
    let defaults = Config::default();
    Config {
        restart: match args.restart {
            Restart::Glucose => RestartPolicy::glucose(),
            Restart::Luby => RestartPolicy::Luby { unit: args.luby_unit },
            Restart::Never => RestartPolicy::Never,
        },
        mode: match args.mode {
            Mode::Focused => ModePolicy::Focused,
            Mode::Stable => ModePolicy::Stable,
            Mode::Switch => ModePolicy::Switch { mode_init: args.mode_init },
        },
        focused_vmtf: args.focused_vmtf,
        bump_reasons: if args.no_bump_reasons { false } else { args.bump_reasons || defaults.bump_reasons },
        kissat_restarts: args.kissat_restarts,
        target_phases: match args.target_phases {
            Target::Off => TargetPhases::Off,
            Target::Stable => TargetPhases::Stable,
            Target::Always => TargetPhases::Always,
        },
        stable_restart_unit: args.stable_restart_unit,
        rephase_int: args.rephase_int,
        walk_enabled: !args.no_walk,
        walk_min_effort: args.walk_min_effort,
        walk_effort_permille: args.walk_effort_permille,
        subsume: !args.no_subsume,
        eager_subsume: args.eager_subsume,
        inprocess_int: args.inprocess_int,
        subsume_min_effort: args.subsume_min_effort,
        subsume_effort_permille: args.subsume_effort_permille,
        factor: args.factor,
        probe: args.probe,
        probe_int: args.probe_int,
        probe_min_effort: args.probe_min_effort,
        probe_effort_permille: args.probe_effort_permille,
        substitute: args.substitute,
        congruence: args.congruence,
        sweep: args.sweep,
        sweep_trace: args.sweep_trace,
        sweep_int: args.sweep_int,
        sweep_min_effort: args.sweep_min_effort,
        sweep_effort_permille: args.sweep_effort_permille,
        sweep_depth: args.sweep_depth,
        sweep_vars: args.sweep_vars,
        sweep_clauses: args.sweep_clauses,
        sweep_query_conflicts: args.sweep_query_conflicts,
        eliminate: args.eliminate,
        vivify_int: if args.no_vivify { 0 } else { defaults.vivify_int },
        watch_saved_position: args.watch_saved_position,
        random_var_freq: args.random_freq,
        seed: args.seed,
        minimize: !args.no_minimize,
        shrink: if args.no_shrink { false } else { args.shrink || defaults.shrink },
        tier1: args.tier1.unwrap_or(defaults.tier1),
        tier2: args.tier2.unwrap_or(defaults.tier2),
        reduce_first: args.reduce_first.unwrap_or(defaults.reduce_first),
        ..defaults
    }
}

/// Checks arguments before anything is read or written (the proof file is truncated on creation).
fn validate(args: &Args, start: Instant) -> Result<(Config, Option<Instant>), String> {
    let config = config(args);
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
    }
    writeln!(out, "c work-ticks {}", solver.stats().work_ticks()).map_err(io_err)?;
    let printed_model = if args.no_model { None } else { model.as_ref() };
    write_solution(&mut out, status, printed_model, cnf.num_vars()).map_err(io_err)?;
    out.flush().map_err(io_err)?;
    Ok(status)
}
