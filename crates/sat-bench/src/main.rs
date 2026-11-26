//! Benchmark external SAT solvers with independently checked models and optional
//! DRAT proofs. Use `sat-bench run --help` and `sat-bench summarize --help`.
//! Exit status alone is not evidence of correctness: contradictory statuses,
//! invalid models, and failed proofs are reported as wrong rather than solved.
//! Wall times are observed with a 1 ms wait4 polling interval, plus scheduler delay.
//! Solver commands are started with `GLIBC_TUNABLES=glibc.malloc.hugetlb=1` (`--no-huge-pages`
//! for 0); each record holds the variable as the harness set it (`launch_glibc_tunables`).

mod confirm;
mod race;
mod summary;

use clap::{Parser, Subcommand};
use sat_types::{
    Cnf, Status, check_model,
    dimacs::{ParseOptions, parse_dimacs, parse_solver_output_bounded, write_dimacs},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    error::Error,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

type Result<T, E = Box<dyn Error + Send + Sync>> = std::result::Result<T, E>;
const OUTPUT_LIMIT: usize = 64 * 1024 * 1024;
const TAIL_LIMIT: usize = 64 * 1024;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    action: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Run solvers and append independently checked results to JSONL.
    ///
    /// Verdicts distinguish verified SAT/proofs, unchecked UNSAT, invalid
    /// models/proofs, inconsistent answers, timeouts, crashes, and unknowns.
    Run(RunArgs),
    /// Check a proof against the independently parsed and canonicalized input.
    ///
    /// Exit codes: 0 verified, 1 rejected, 2 error, 3 inconclusive.
    CheckProof {
        input: PathBuf,
        proof: PathBuf,
        #[arg(long, default_value = "tools/bin/drat-trim")]
        drat_trim: PathBuf,
        #[arg(long, default_value_t = 60)]
        timeout: u64,
        #[arg(long)]
        forward: bool,
    },
    /// Run a paired sequential race, or replay recorded runs.
    Race(race::RaceArgs),
    /// Analyze a complete paired confirmation against its cohort manifests.
    Confirm(confirm::ConfirmArgs),
    /// Print Markdown statistics and disagreements; exit nonzero for wrong answers.
    Summarize {
        /// JSONL result files to aggregate.
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Override the per-record timeout used for PAR-2 penalties, in seconds.
        #[arg(long)]
        timeout: Option<f64>,
        /// Manifest defining the complete status-labelled cohort.
        #[arg(long)]
        manifest: Option<PathBuf>,
    },
}
#[derive(Parser, Clone)]
struct RunArgs {
    /// Solver NAME='COMMAND {input} [{proof}] [{seed}]'; shell-style quoting, no shell.
    /// `{seed}` expands to the repeat index (0, 1, ...), so `--repeat N` can vary the seed.
    #[arg(long, required = true)]
    solver: Vec<String>,
    /// CNF files or directories recursively searched for .cnf and .cnf.xz.
    #[arg(long, required = true, num_args = 1..)]
    instances: Vec<PathBuf>,
    /// Solver wall-clock timeout in seconds.
    #[arg(long)]
    timeout: f64,
    #[arg(skip)]
    tick_limit: Option<u64>,
    /// Append JSONL records to this file.
    #[arg(long)]
    out: PathBuf,
    /// Concurrent workers; parallel timing is not suitable for performance claims.
    #[arg(long, default_value_t = 1)]
    jobs: usize,
    /// Check UNSAT proofs when the solver template includes {proof}.
    #[arg(long)]
    proof_check: bool,
    /// Proof checker timeout in seconds.
    #[arg(long, default_value_t = 60)]
    proof_timeout: u64,
    /// Path to the drat-trim executable.
    #[arg(long, default_value = "tools/bin/drat-trim")]
    drat_trim: PathBuf,
    /// Retain generated proof files and report their directory.
    #[arg(long)]
    keep_proofs: bool,
    /// Number of repetitions per solver and instance; use `{seed}` to make them differ.
    #[arg(long, default_value_t = 1)]
    repeat: usize,
    /// Optional label recorded with every run.
    #[arg(long)]
    tag: Option<String>,
    /// Record a named numeric solver comment in solver_stats (repeatable; missing/ambiguous values are null).
    #[arg(long, value_name = "NAME")]
    stat: Vec<String>,
    /// Directory for decompressed instances (default: repository .cache/sat-bench).
    #[arg(long)]
    cache_dir: Option<PathBuf>,
    /// Start the solver commands with `glibc.malloc.hugetlb=0` in `GLIBC_TUNABLES`, whatever
    /// this process's environment says. Without the flag an assignment of that tunable in the
    /// environment is passed on, and 1 (transparent huge pages for `malloc`) is the default.
    #[arg(long)]
    no_huge_pages: bool,
}
#[derive(Clone)]
struct Solver {
    name: String,
    template: String,
    words: Vec<String>,
    exe: PathBuf,
    hash: String,
}
struct Instance {
    original: PathBuf,
    plain: PathBuf,
    hash: String,
    cnf: Cnf,
    warnings: Vec<String>,
}
#[derive(Default)]
struct Process {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    truncated: bool,
    wall: f64,
    user: f64,
    sys: f64,
    rss: i64,
    exit: Option<i32>,
    signal: Option<i32>,
    timeout: bool,
}

fn sha_file(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(format!("{:x}", hash.finalize()))
}
fn executable(name: &str) -> Result<PathBuf> {
    let p = Path::new(name);
    if p.components().count() > 1 {
        return Ok(fs::canonicalize(p)?);
    }
    for dir in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
        let p = dir.join(name);
        if p.is_file() {
            return Ok(fs::canonicalize(p)?);
        }
    }
    Err(format!("executable not found: {name}").into())
}
fn solvers(args: &[String]) -> Result<Vec<Solver>> {
    args.iter()
        .map(|s| {
            let (name, template) = s.split_once('=').ok_or("solver must be NAME=COMMAND")?;
            let words = shell_words::split(template)?;
            if name.is_empty() || words.is_empty() || !words.iter().any(|w| w.contains("{input}")) {
                return Err("solver requires a name, executable, and {input}".into());
            }
            if words[0].contains('{') {
                return Err("solver executable cannot contain placeholders".into());
            }
            let exe = executable(&words[0])?;
            Ok(Solver { name: name.into(), template: template.into(), hash: sha_file(&exe)?, exe, words })
        })
        .collect()
}
fn discover(path: &Path, out: &mut Vec<PathBuf>, excluded: &[PathBuf]) -> Result<()> {
    if path.is_dir() {
        if excluded.iter().any(|excluded| fs::canonicalize(path).is_ok_and(|actual| actual == *excluded)) {
            return Ok(());
        }
        let mut entries = fs::read_dir(path)?.map(|e| e.map(|x| x.path())).collect::<std::io::Result<Vec<_>>>()?;
        entries.sort();
        for p in entries {
            if p.is_dir() && !p.is_symlink() {
                discover(&p, out, excluded)?;
            } else if p.is_file() && (p.to_string_lossy().ends_with(".cnf") || p.to_string_lossy().ends_with(".cnf.xz"))
            {
                out.push(p);
            }
        }
    } else if path.is_file() {
        out.push(path.to_path_buf());
    } else {
        return Err(format!("instance not found: {}", path.display()).into());
    }
    Ok(())
}
fn load_instance(path: &Path, cache: &Path) -> Result<Instance> {
    let original = fs::canonicalize(path)?;
    let plain = if path.to_string_lossy().ends_with(".xz") {
        let hash = sha_file(&original)?;
        fs::create_dir_all(cache)?;
        let target = cache.join(format!("{hash}.cnf"));
        if !target.exists() {
            let mut tmp = tempfile::NamedTempFile::new_in(cache)?;
            let status = Command::new("xz").arg("-dc").arg(&original).stdout(Stdio::from(tmp.reopen()?)).status()?;
            if !status.success() {
                return Err(format!("xz failed for {}", original.display()).into());
            }
            tmp.flush()?;
            tmp.persist(&target)?;
        }
        fs::canonicalize(target)?
    } else {
        original.clone()
    };
    let hash = sha_file(&plain)?;
    let bytes = fs::read(&plain)?;
    let parsed = match parse_dimacs(&bytes, ParseOptions::default()) {
        Ok(p) => p,
        Err(e) => {
            let mut p = parse_dimacs(&bytes, ParseOptions { relaxed: true })?;
            p.warnings.insert(0, format!("strict DIMACS parsing failed: {e}"));
            p
        }
    };
    Ok(Instance { original, plain, hash, cnf: parsed.cnf, warnings: parsed.warnings })
}
fn drain(mut stream: impl Read, limit: usize, tail: bool) -> (Vec<u8>, bool) {
    let mut out = Vec::new();
    let mut buf = [0; 16384];
    let mut truncated = false;
    while let Ok(n) = stream.read(&mut buf) {
        if n == 0 {
            break;
        }
        if tail {
            out.extend_from_slice(&buf[..n]);
            if out.len() > limit {
                let remove = out.len() - limit;
                out.drain(..remove);
                truncated = true;
            }
        } else {
            let take = n.min(limit.saturating_sub(out.len()));
            out.extend_from_slice(&buf[..take]);
            truncated |= take < n;
        }
    }
    (out, truncated)
}
fn process(cmd: &mut Command, timeout: f64) -> Result<Process> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    // A separate process group lets a timeout terminate solver descendants too.
    unsafe {
        cmd.pre_exec(|| if libc::setpgid(0, 0) == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) });
    }
    let start = Instant::now();
    let mut child = cmd.spawn()?;
    let pid = child.id() as i32;
    let stdout = child.stdout.take().ok_or("missing stdout")?;
    let stderr = child.stderr.take().ok_or("missing stderr")?;
    let a = thread::spawn(move || drain(stdout, OUTPUT_LIMIT, false));
    let b = thread::spawn(move || drain(stderr, TAIL_LIMIT, true));
    let mut status = 0;
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    let mut timed_out = false;
    let mut term = None;
    loop {
        let r = unsafe { libc::wait4(pid, &mut status, libc::WNOHANG, &mut usage) };
        if r == pid {
            break;
        }
        if r < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e.into());
        }
        if !timed_out && start.elapsed().as_secs_f64() >= timeout {
            timed_out = true;
            term = Some(Instant::now());
            unsafe {
                libc::kill(-pid, libc::SIGTERM);
            }
        }
        if term.is_some_and(|t| t.elapsed() >= Duration::from_millis(200)) {
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
            term = None;
        }
        thread::sleep(Duration::from_millis(1));
    }
    let wall = start.elapsed().as_secs_f64();
    // Reap the leader first, then close any inherited output pipes in descendants.
    unsafe {
        libc::kill(-pid, libc::SIGKILL);
    }
    let (stdout, truncated) = a.join().map_err(|_| "stdout reader panicked")?;
    let (stderr, _) = b.join().map_err(|_| "stderr reader panicked")?;
    Ok(Process {
        stdout,
        stderr,
        truncated,
        wall,
        user: usage.ru_utime.tv_sec as f64 + usage.ru_utime.tv_usec as f64 / 1e6,
        sys: usage.ru_stime.tv_sec as f64 + usage.ru_stime.tv_usec as f64 / 1e6,
        rss: usage.ru_maxrss,
        exit: libc::WIFEXITED(status).then(|| libc::WEXITSTATUS(status)),
        signal: libc::WIFSIGNALED(status).then(|| libc::WTERMSIG(status)),
        timeout: timed_out,
    })
}
/// Result of checking an UNSAT proof with drat-trim.
#[derive(Copy, Clone, Debug, PartialEq)]
enum ProofCheck {
    Verified,
    /// The checker positively rejected the proof.
    Rejected,
    /// The requested solver artifact was not produced.
    Missing,
    /// The checker could not decide. Not evidence of a wrong answer.
    Inconclusive,
}

fn classify(
    p: &Process,
    status: Option<Status>,
    parsed_ok: bool,
    model_ok: bool,
    proof: Option<ProofCheck>,
) -> &'static str {
    if p.timeout {
        return "timeout";
    }
    if p.signal.is_some() || !matches!(p.exit, Some(0 | 10 | 20)) {
        return "crash";
    }
    if !parsed_ok || status.is_none() || status.is_some_and(|s| Some(s.exit_code()) != p.exit) {
        return "inconsistent";
    }
    match status.unwrap() {
        Status::Sat => {
            if model_ok {
                "sat_verified"
            } else {
                "sat_invalid_model"
            }
        }
        Status::Unsat => match proof {
            Some(ProofCheck::Verified) => "unsat_proof_verified",
            Some(ProofCheck::Rejected) => "unsat_proof_failed",
            Some(ProofCheck::Missing) => "unsat_proof_missing",
            Some(ProofCheck::Inconclusive) => "unsat_proof_inconclusive",
            None => "unsat_unchecked",
        },
        Status::Unknown => "unknown",
    }
}
fn solver_command(solver: &Solver, instance: &Instance, proof: &Path, seed: usize, ticks: Option<u64>) -> Command {
    let input = instance.plain.to_string_lossy();
    let proof = proof.to_string_lossy();
    let seed = seed.to_string();
    let mut command = Command::new(&solver.exe);
    command.args(solver.words[1..].iter().map(|word| {
        word.replace("{input}", &input)
            .replace("{proof}", &proof)
            .replace("{seed}", &seed)
            .replace("{ticks}", &ticks.map_or_else(String::new, |n| n.to_string()))
    }));
    command
}

/// The glibc tunable that makes `malloc` ask the kernel for transparent huge pages.
const HUGE_PAGES_TUNABLE: &str = "glibc.malloc.hugetlb";

/// Whether glibc (2.44) ignores this value of `GLIBC_TUNABLES` as a whole: its last entry
/// has no `=`, or some entry has two.
fn glibc_rejects(tunables: &str) -> bool {
    if tunables.is_empty() {
        return false;
    }
    let mut last_assigns = false;
    for item in tunables.split(':') {
        let signs = item.matches('=').count();
        if signs > 1 {
            return true;
        }
        last_assigns = signs == 1;
    }
    !last_assigns
}

/// Refuses a `GLIBC_TUNABLES` in the harness's own environment that cannot be passed on with
/// a known meaning: one that is not text, or one glibc ignores as a whole (changing an entry
/// of it could switch on what glibc was ignoring).
fn check_tunables() -> Result<()> {
    match std::env::var("GLIBC_TUNABLES") {
        Err(std::env::VarError::NotUnicode(_)) => Err("GLIBC_TUNABLES is not valid UTF-8".into()),
        Ok(tunables) if glibc_rejects(&tunables) => {
            Err("glibc ignores this GLIBC_TUNABLES (malformed entry): correct or unset it".into())
        }
        _ => Ok(()),
    }
}

/// `GLIBC_TUNABLES` for the commands the harness starts, from the harness's own environment
/// (see [`check_tunables`]). With the huge-page tunable at 1 every solver we run takes less
/// wall time while its search stays the same (`docs/experiments/2026-11-26-spectral-uses.md`,
/// section M). `no_huge_pages` sets it to 0 whatever that environment says; otherwise a
/// value that assigns the tunable is passed on unchanged, and 1 is added to one that does
/// not. Other entries are kept.
///
/// The result is what the started command finds in its environment and what the record's
/// `launch_glibc_tunables` holds. A solver template can still change it for the solver
/// (`env GLIBC_TUNABLES=... solver`, or our solver's `--no-huge-pages`); the record's command
/// then says so.
fn launch_tunables(no_huge_pages: bool) -> String {
    let inherited = std::env::var("GLIBC_TUNABLES").unwrap_or_default();
    let ours = |item: &&str| item.split_once('=').is_some_and(|(name, _)| name == HUGE_PAGES_TUNABLE);
    if !no_huge_pages && inherited.split(':').any(|item| ours(&item)) {
        return inherited;
    }
    let mut items: Vec<&str> = inherited.split(':').filter(|item| !item.is_empty() && !ours(item)).collect();
    let assignment = format!("{HUGE_PAGES_TUNABLE}={}", u8::from(!no_huge_pages));
    items.push(&assignment);
    items.join(":")
}

#[derive(Default)]
struct CheckedOutput {
    claimed: Option<Status>,
    parsed: bool,
    model_ok: bool,
    errors: Vec<String>,
    work_ticks: Option<u64>,
    stats: serde_json::Map<String, Value>,
}

/// Counts remain integers, including u64 values outside the exact range of f64.
fn stat_value(token: &str) -> Value {
    if token.contains(['.', 'e', 'E']) {
        token.parse::<f64>().ok().and_then(serde_json::Number::from_f64).map_or(Value::Null, Value::Number)
    } else if let Ok(n) = token.parse::<u64>() {
        Value::from(n)
    } else {
        token.parse::<i64>().map_or(Value::Null, Value::from)
    }
}

fn collect_stats(text: &str, names: &[String], output: &mut CheckedOutput) {
    for line in text.lines() {
        let Some(comment) = line.strip_prefix("c ") else { continue };
        if output.work_ticks.is_none() {
            output.work_ticks = comment.strip_prefix("work-ticks ").and_then(|s| s.trim().parse().ok());
        }
        if names.is_empty() {
            if output.work_ticks.is_some() {
                break;
            }
            continue;
        }
        let mut words = comment.split_ascii_whitespace();
        let Some(label) = words.next() else { continue };
        // CaDiCaL and Kissat also print "name: value ...rate/units...".
        let name = label.strip_suffix(':').unwrap_or(label);
        if names.binary_search_by(|s| s.as_str().cmp(name)).is_err() {
            continue;
        }
        if let Some(previous) = output.stats.get_mut(name) {
            *previous = Value::Null;
        } else {
            let value = words.next().filter(|_| label.ends_with(':') || words.next().is_none());
            output.stats.insert(name.to_owned(), value.map_or(Value::Null, stat_value));
        }
    }
}

fn check_output(process: &Process, instance: &Instance, names: &[String]) -> CheckedOutput {
    let mut result = CheckedOutput::default();
    let stderr = String::from_utf8_lossy(&process.stderr);
    if !stderr.is_empty() {
        result.errors.push(format!("stderr tail: {stderr}"));
    }
    if process.truncated {
        result.errors.push("stdout exceeded 64 MiB limit".into());
        return result;
    }
    let text = match std::str::from_utf8(&process.stdout) {
        Ok(text) => text,
        Err(e) => {
            result.errors.push(format!("solver output: {e}"));
            return result;
        }
    };
    collect_stats(text, names, &mut result);
    match parse_solver_output_bounded(text, instance.cnf.num_vars()) {
        Ok(output) => {
            result.parsed = true;
            result.claimed = output.status;
            if output.status == Some(Status::Sat) {
                match output.model {
                    Some(model) => match check_model(&instance.cnf, &model) {
                        Ok(()) => result.model_ok = true,
                        Err(e) => result.errors.push(e.to_string()),
                    },
                    None => result.errors.push("SAT output has no model".into()),
                }
            }
        }
        Err(e) => result.errors.push(format!("solver output: {e}")),
    }
    result
}

// drat-trim's DIMACS parser interprets some comment text as a header or
// clauses. Always serialize the independently parsed formula, never the input.
fn canonical_cnf(instance: &Instance, temp: &Path) -> Result<tempfile::NamedTempFile> {
    let mut file = tempfile::NamedTempFile::new_in(temp)?;
    write_dimacs(&mut file, &instance.cnf)?;
    file.flush()?;
    Ok(file)
}

fn check_proof(
    checker: &Path,
    timeout: u64,
    forward: bool,
    instance: &Instance,
    proof: &Path,
    temp: &Path,
) -> (ProofCheck, Value) {
    if !proof.is_file() {
        return (ProofCheck::Missing, json!({"verified": false, "error": "proof file missing"}));
    }
    let result = (|| -> Result<Process> {
        let input = canonical_cnf(instance, temp)?;
        let mut command = Command::new(checker);
        command.arg(input.path()).arg(proof).arg("-t").arg(timeout.to_string());
        if forward {
            command.arg("-f");
        }
        process(&mut command, timeout as f64 + 1.0)
    })();
    match result {
        Ok(process) => {
            let output = String::from_utf8_lossy(&process.stdout);
            let says = |verdict: &str| output.lines().any(|line| line.trim() == verdict);
            // drat-trim reports its own time limit as `s TIMEOUT` with exit code 0.
            let check = if process.timeout || process.signal.is_some() || process.truncated || says("s TIMEOUT") {
                ProofCheck::Inconclusive
            } else if says("s NOT VERIFIED") {
                ProofCheck::Rejected
            } else if process.exit == Some(0) && says("s VERIFIED") {
                ProofCheck::Verified
            } else {
                ProofCheck::Inconclusive
            };
            let info = json!({
                "verified": check == ProofCheck::Verified,
                "wall_seconds": process.wall,
                "timeout": process.timeout,
                "exit_code": process.exit,
                "signal": process.signal,
                "output": output,
                "stderr_tail": String::from_utf8_lossy(&process.stderr),
            });
            (check, info)
        }
        Err(e) => (ProofCheck::Inconclusive, json!({"verified": false, "error": e.to_string()})),
    }
}

struct RunResult {
    process: Process,
    output: CheckedOutput,
    verdict: &'static str,
    proof_info: Value,
}

fn build_record(
    args: &RunArgs,
    solver: &Solver,
    instance: &Instance,
    index: usize,
    proof: &Path,
    meta: &Value,
    result: RunResult,
) -> Value {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64();
    let p = result.process;
    let claimed = result.output.claimed.map(|status| match status {
        Status::Sat => "SAT",
        Status::Unsat => "UNSAT",
        Status::Unknown => "UNKNOWN",
    });
    let error = if result.output.errors.is_empty() { None } else { Some(result.output.errors.join("; ")) };
    let mut record = json!({
        "timestamp": stamp,
        "tag": args.tag,
        "repo": meta,
        "jobs": args.jobs,
        "instance": {
            "path": instance.original, "sha256": instance.hash,
            "vars": instance.cnf.num_vars(), "clauses": instance.cnf.num_clauses(),
            "warnings": instance.warnings,
        },
        "solver": {
            "name": solver.name, "command": solver.template,
            "executable": solver.exe, "sha256": solver.hash,
        },
        "repeat": index % args.repeat,
        "timeout_seconds": args.timeout,
        "tick_limit": args.tick_limit,
        "launch_glibc_tunables": launch_tunables(args.no_huge_pages),
        "wall_seconds": p.wall,
        "user_seconds": p.user,
        "sys_seconds": p.sys,
        // wait4 includes the forked harness image before exec; not a solver-only measurement.
        "max_rss_kb_including_pre_exec_harness": p.rss,
        "exit_code": p.exit,
        "signal": p.signal,
        "claimed_status": claimed,
        "verdict": result.verdict,
        "proof_check": result.proof_info,
        "proof_path": if args.keep_proofs && proof.exists() { Some(proof) } else { None },
        "error": error,
    });
    if let Some(ticks) = result.output.work_ticks {
        record["work_ticks"] = json!(ticks);
    }
    if !args.stat.is_empty() {
        let mut stats = result.output.stats;
        for name in &args.stat {
            if !stats.contains_key(name) {
                stats.insert(name.clone(), Value::Null);
            }
        }
        record["solver_stats"] = Value::Object(stats);
    }
    record
}

fn run_one(args: &RunArgs, solver: &Solver, instance: &Instance, index: usize, temp: &Path, meta: &Value) -> Value {
    let proof = temp.join(format!("proof-{index}.drat"));
    let mut command = solver_command(solver, instance, &proof, index % args.repeat, args.tick_limit);
    command.env("GLIBC_TUNABLES", launch_tunables(args.no_huge_pages));
    let result = match process(&mut command, args.timeout) {
        Err(error) => RunResult {
            process: Process::default(),
            output: CheckedOutput { errors: vec![error.to_string()], ..CheckedOutput::default() },
            verdict: "crash",
            proof_info: Value::Null,
        },
        Ok(process) => {
            let output = check_output(&process, instance, &args.stat);
            let mut proof_info = Value::Null;
            let mut proof_check = None;
            if output.claimed == Some(Status::Unsat)
                && !process.timeout
                && process.exit == Some(20)
                && args.proof_check
                && (solver.template.contains("{proof}") || instance.cnf.clauses().any(|clause| clause.is_empty()))
            {
                let (check, info) = if !solver.template.contains("{proof}") {
                    (ProofCheck::Verified, json!({"verified": true, "trivial": "input contains the empty clause"}))
                } else {
                    check_proof(&args.drat_trim, args.proof_timeout, false, instance, &proof, temp)
                };
                proof_check = Some(check);
                proof_info = info;
            }
            let verdict = classify(&process, output.claimed, output.parsed, output.model_ok, proof_check);
            RunResult { process, output, verdict, proof_info }
        }
    };
    if !args.keep_proofs {
        let _ = fs::remove_file(&proof);
    }
    build_record(args, solver, instance, index, &proof, meta, result)
}
fn metadata() -> Value {
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
    };
    let commit = git(&["rev-parse", "HEAD"]);
    let dirty = git(&["status", "--porcelain"]).map(|s| !s.is_empty());
    let hostname = fs::read_to_string("/etc/hostname").ok().map(|s| s.trim().to_owned());
    let cpu = fs::read_to_string("/proc/cpuinfo").ok().and_then(|s| {
        s.lines().find_map(|l| {
            l.strip_prefix("model name").and_then(|v| v.split_once(':')).map(|(_, v)| v.trim().to_owned())
        })
    });
    json!({"commit":commit,"dirty":dirty,"hostname":hostname,"cpu_model":cpu})
}
fn run(mut args: RunArgs) -> Result<()> {
    args.stat.sort_unstable();
    args.stat.dedup();
    check_tunables()?;
    if args.jobs == 0 || args.repeat == 0 || !args.timeout.is_finite() || args.timeout <= 0.0 || args.proof_timeout == 0
    {
        return Err("jobs, repeat and timeouts must be positive".into());
    }
    if args.jobs > 1 {
        eprintln!("warning: parallel timings are for correctness sweeps, not performance claims");
    }
    let solvers = solvers(&args.solver)?;
    let repo = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|path| PathBuf::from(path.trim()))
        .unwrap_or(std::env::current_dir()?);
    let cache = args.cache_dir.clone().unwrap_or_else(|| repo.join(".cache/sat-bench"));
    fs::create_dir_all(&cache)?;
    let excluded = vec![fs::canonicalize(&cache)?];
    let mut paths = Vec::new();
    for path in &args.instances {
        discover(path, &mut paths, &excluded)?;
    }
    paths.sort();
    paths.dedup();
    if paths.is_empty() {
        return Err("no instances found".into());
    }
    let instances: Vec<Instance> = paths.iter().map(|p| load_instance(p, &cache)).collect::<Result<_>>()?;
    let temp = tempfile::Builder::new().prefix("sat-bench-").tempdir()?;
    let (root, temp) = if args.keep_proofs { (temp.keep(), None) } else { (temp.path().to_path_buf(), Some(temp)) };
    let meta = metadata();
    let total =
        instances.len().checked_mul(solvers.len()).and_then(|n| n.checked_mul(args.repeat)).ok_or("too many runs")?;
    let mut output = OpenOptions::new().create(true).append(true).open(&args.out)?;
    let next = Arc::new(AtomicUsize::new(0));
    let (tx, rx) = mpsc::channel();
    thread::scope(|scope| -> Result<()> {
        for _ in 0..args.jobs.min(total) {
            let next = Arc::clone(&next);
            let tx = tx.clone();
            let args = &args;
            let solvers = &solvers;
            let instances = &instances;
            let root = &root;
            let meta = &meta;
            scope.spawn(move || {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= total {
                        break;
                    }
                    let block = i / solvers.len();
                    let instance_index = block / args.repeat;
                    let repeat = block % args.repeat;
                    let solver_index = (i % solvers.len() + instance_index + repeat) % solvers.len();
                    let instance = &instances[instance_index];
                    let solver = &solvers[solver_index];
                    let i = (instance_index * solvers.len() + solver_index) * args.repeat + repeat;
                    if tx.send(run_one(args, solver, instance, i, root, meta)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(tx);
        for record in rx {
            serde_json::to_writer(&mut output, &record)?;
            writeln!(output)?;
        }
        Ok(())
    })?;
    if args.keep_proofs {
        eprintln!("proofs retained in {}", root.display());
    } else {
        drop(temp);
    }
    Ok(())
}
fn main() {
    let result: Result<bool> = match Cli::parse().action {
        Action::Run(args) => run(args).map(|()| false),
        Action::CheckProof { input, proof, drat_trim, timeout, forward } => {
            let result = (|| -> Result<ProofCheck> {
                let temp = tempfile::tempdir()?;
                let instance = load_instance(&input, temp.path())?;
                let mut proof_copy = tempfile::NamedTempFile::new_in(temp.path())?;
                std::io::copy(&mut File::open(&proof)?, &mut proof_copy)?;
                proof_copy.flush()?;
                println!("input: {} sha256={}", input.display(), sha_file(&input)?);
                println!("proof: {} sha256={}", proof.display(), sha_file(proof_copy.path())?);
                println!(
                    "relaxed parsing: {}",
                    instance.warnings.iter().any(|w| w.starts_with("strict DIMACS parsing failed:"))
                );
                println!(
                    "This verifies a proof stream against a formula; it does not establish whether the solver answered UNSAT."
                );
                let canonical = canonical_cnf(&instance, temp.path())?;
                println!("canonical formula sha256={}", sha_file(canonical.path())?);
                let (check, info) =
                    check_proof(&drat_trim, timeout, forward, &instance, proof_copy.path(), temp.path());
                if check == ProofCheck::Missing {
                    return Err("proof file missing".into());
                }
                eprintln!("{info}");
                Ok(check)
            })();
            match result {
                Ok(ProofCheck::Verified) => {
                    println!("verified");
                    Ok(false)
                }
                Ok(ProofCheck::Rejected) => {
                    println!("rejected");
                    Ok(true)
                }
                Ok(ProofCheck::Inconclusive) => {
                    println!("inconclusive");
                    std::process::exit(3)
                }
                Ok(ProofCheck::Missing) => unreachable!(),
                Err(e) => Err(e),
            }
        }
        Action::Race(args) => race::race(args).map(|()| false),
        Action::Confirm(args) => confirm::confirm(args),
        Action::Summarize { files, timeout, manifest } => {
            summary::summarize(&files, timeout, manifest.as_deref()).map_err(|e| e.to_string().into())
        }
    };
    match result {
        Ok(false) => {}
        Ok(true) => std::process::exit(1),
        Err(e) => {
            eprintln!("sat-bench: {e}");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_comments_preserve_large_counters_and_do_not_guess_ambiguous_values() {
        let names = ["ambiguous", "cycles", "overflow", "seconds", "timeline"].map(str::to_owned);
        let mut out = CheckedOutput::default();
        collect_stats(
            "c cycles: 18446744073709551615 events\nc ambiguous 20\nc ambiguous 21\n\
             c seconds 0.125\nc overflow 18446744073709551616\nc timeline 4 5\nc other 19\nc work-ticks 91",
            &names,
            &mut out,
        );
        assert_eq!(out.stats["cycles"].as_u64(), Some(u64::MAX));
        assert_eq!(out.stats["seconds"], 0.125);
        assert!(["ambiguous", "overflow", "timeline"].iter().all(|&k| out.stats[k].is_null()));
        assert!(!out.stats.contains_key("other"));
        assert_eq!(out.work_ticks, Some(91));
    }

    #[test]
    fn checker_requires_explicit_verdict_and_canonical_input() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let input = temp.path().join("input.cnf");
        let proof = temp.path().join("proof");
        let checker = temp.path().join("checker");
        fs::write(&input, "p cnf 2 2\n1\nc comment\n2 0\n-1 0\n").unwrap();
        fs::write(&proof, "").unwrap();
        let instance = load_instance(&input, temp.path()).unwrap();
        let run = |script: &str| {
            fs::write(&checker, format!("#!/bin/sh\n{script}\n")).unwrap();
            fs::set_permissions(&checker, fs::Permissions::from_mode(0o755)).unwrap();
            check_proof(&checker, 5, false, &instance, &proof, temp.path()).0
        };
        assert_eq!(run("grep -q '^1 2 0$' \"$1\" && echo 's VERIFIED'"), ProofCheck::Verified);
        assert_eq!(run("echo 's NOT VERIFIED'; exit 1"), ProofCheck::Rejected);
        assert_eq!(run("echo 'out of memory' >&2; exit 1"), ProofCheck::Inconclusive);
        assert_eq!(run("kill -9 $$"), ProofCheck::Inconclusive);
        fs::remove_file(&proof).unwrap();
        assert_eq!(check_proof(&checker, 5, false, &instance, &proof, temp.path()).0, ProofCheck::Missing);
    }
    #[test]
    fn verdicts_reject_bad_claims() {
        let mut p = Process { exit: Some(10), ..Process::default() };
        assert_eq!(classify(&p, Some(Status::Sat), true, true, None), "sat_verified");
        assert_eq!(classify(&p, Some(Status::Sat), true, false, None), "sat_invalid_model");
        assert_eq!(classify(&p, Some(Status::Unsat), true, false, None), "inconsistent");
        p.exit = Some(20);
        assert_eq!(classify(&p, Some(Status::Unsat), true, false, Some(ProofCheck::Rejected)), "unsat_proof_failed");
        assert_eq!(classify(&p, Some(Status::Unsat), true, false, Some(ProofCheck::Verified)), "unsat_proof_verified");
        assert_eq!(
            classify(&p, Some(Status::Unsat), true, false, Some(ProofCheck::Inconclusive)),
            "unsat_proof_inconclusive"
        );
        assert_eq!(classify(&p, Some(Status::Unsat), true, false, None), "unsat_unchecked");
        p.timeout = true;
        assert_eq!(classify(&p, None, false, false, None), "timeout");
        p.timeout = false;
        p.exit = Some(1);
        assert_eq!(classify(&p, None, false, false, None), "crash");
    }
}
