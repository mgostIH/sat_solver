use super::*;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader};
use std::sync::Mutex;

#[derive(Parser, Clone)]
pub struct RaceArgs {
    /// NAME=COMMAND for live runs; NAME for replay (omit to use all recorded arms).
    #[arg(long)]
    arm: Vec<String>,
    /// Name of the baseline arm.
    #[arg(long)]
    incumbent: String,
    /// CNF files or directories (not needed for replay).
    #[arg(long, num_args = 1..)]
    instances: Vec<PathBuf>,
    /// TSV with sha256 and family columns; GBD sets also match hash filenames.
    #[arg(long)]
    set: Option<PathBuf>,
    #[arg(long, default_value_t = 20.0)]
    timeout: f64,
    /// Deterministic work budget; wall timeout remains a safety limit.
    #[arg(long)]
    tick_limit: Option<u64>,
    /// Minimum challenger budget in ticks (defaults to one quarter of the budget).
    #[arg(long)]
    cap_min_ticks: Option<u64>,
    #[arg(long, default_value_t = 16)]
    jobs: usize,
    /// Append all race records here.
    #[arg(long)]
    out: Option<PathBuf>,
    /// Persistent incumbent JSONL cache.
    #[arg(long)]
    cache: Option<PathBuf>,
    #[arg(long, default_value = "/tmp/sat-bench-cache")]
    cache_dir: PathBuf,
    #[arg(long, default_value = "0")]
    salt: String,
    #[arg(long, default_value_t = 0.05)]
    margin: f64,
    #[arg(long, default_value_t = 3.0)]
    z: f64,
    #[arg(long, default_value_t = 2.0)]
    cap_factor: f64,
    #[arg(long, default_value_t = 5.0)]
    cap_min: f64,
    #[arg(long)]
    max_instances: Option<usize>,
    #[arg(long, default_value_t = 20)]
    min_families: usize,
    /// Apply the stopping rule only after each complete wave of this many blocks, taken in
    /// the fixed random block order (not completion order), and once at the end.
    #[arg(long, default_value_t = 32)]
    wave: usize,
    /// Minimum non-tie blocks before any decision: an all-tie prefix has zero estimated
    /// variance and would otherwise look "equivalent".
    #[arg(long, default_value_t = 20)]
    min_nonties: usize,
    /// Replay recorded JSONL files, using their repeat as seed.
    #[arg(long, num_args = 1..)]
    replay: Vec<PathBuf>,
}

#[derive(Clone)]
struct Block {
    sha: String,
    family: String,
    seed: usize,
    path: Option<PathBuf>,
    records: HashMap<String, Value>,
}

#[derive(Default)]
struct Stats {
    blocks: usize,
    /// Sum of block signs (+1 win, -1 loss, 0 tie): the decision statistic.
    sum: f64,
    /// Per family: blocks and sign sum, for the cluster-robust standard error.
    groups: HashMap<String, (usize, f64)>,
    /// Log-ratio sums with capped challengers scored as unsolved (low) or at their cap (high).
    log_low: f64,
    log_high: f64,
    wins: usize,
    losses: usize,
    ties: usize,
    incumbent_solved: usize,
    solved: usize,
    core: f64,
    cap_saved: f64,
    cache_saved: f64,
    decision: Option<&'static str>,
    /// Blocks observed when the decision was made.
    decided_at: Option<usize>,
    wall_timeouts: usize,
}

/// One block's comparison. A capped challenger is only known to need more than its cap:
/// scoring it at the cap understates its loss and scoring it as unsolved (2T) overstates
/// it, so the true log-ratio lies in `[log_low, log_high]`. Only the sign is exact under
/// capping, which is why decisions use it.
struct BlockScore {
    sign: i8,
    log_low: f64,
    log_high: f64,
}

fn solved(record: &Value) -> bool {
    matches!(
        record["verdict"].as_str(),
        Some("sat_verified" | "unsat_proof_verified" | "unsat_unchecked" | "unsat_proof_inconclusive")
    )
}

fn wall(record: &Value) -> Result<f64> {
    let t = record["wall_seconds"].as_f64().ok_or("missing wall_seconds")?;
    if !t.is_finite() || t < 0.0 {
        return Err("invalid wall_seconds".into());
    }
    Ok(t)
}
/// Candidate's paired win sign, with the race's symmetric timing tie band.
pub(super) fn block_sign(a: bool, b: bool, x: f64, y: f64, smoothing: f64) -> i8 {
    if !a && !b || a && b && (x - y).abs() <= smoothing.max(0.1 * x.max(y)) {
        0
    } else if !a || a && b && y < x {
        1
    } else {
        -1
    }
}

fn score(inc: &Value, arm: &Value, timeout: f64, tick_limit: Option<u64>) -> Result<BlockScore> {
    for record in [inc, arm] {
        if !solved(record) && !matches!(record["verdict"].as_str(), Some("timeout" | "unknown")) {
            return Err(format!("invalid race verdict: {}", record["verdict"]).into());
        }
    }
    if solved(inc)
        && solved(arm)
        && inc["claimed_status"].is_string()
        && arm["claimed_status"].is_string()
        && inc["claimed_status"] != arm["claimed_status"]
    {
        return Err("conflicting solver answers in race block".into());
    }
    let (a, b) = (solved(inc), solved(arm));
    let metric = |record: &Value| -> Result<f64> {
        if tick_limit.is_some() {
            record["work_ticks"].as_u64().map(|n| n as f64).ok_or_else(|| "missing work_ticks".into())
        } else {
            wall(record)
        }
    };
    let limit = tick_limit.map_or(timeout, |n| n as f64);
    let smoothing = tick_limit.map_or(1.0, |n| n as f64 / 20.0);
    let x = if a { metric(inc)? } else { 2.0 * limit };
    let y = if b { metric(arm)? } else { 2.0 * limit };
    let capped = arm["race"]["capped"].as_bool() == Some(true);
    let cap = if !capped {
        y
    } else if tick_limit.is_some() {
        arm["race"]["cap"].as_f64().ok_or("missing tick cap")?
    } else {
        wall(arm)?
    };
    let sign = block_sign(a, b, x, y, smoothing);
    Ok(BlockScore {
        sign,
        log_low: ((x + smoothing) / (y + smoothing)).ln(),
        log_high: ((x + smoothing) / (cap + smoothing)).ln(),
    })
}

impl Stats {
    fn interval(&self) -> (usize, f64, f64) {
        if self.blocks == 0 {
            return (0, 0.0, f64::INFINITY);
        }
        let mean = self.sum / self.blocks as f64;
        let se = self.groups.values().map(|(n, sum)| (sum - *n as f64 * mean).powi(2)).sum::<f64>().sqrt()
            / self.blocks as f64;
        (self.groups.len(), mean, se)
    }
    fn observe(
        &mut self,
        family: &str,
        inc: &Value,
        arm: &Value,
        args: &RaceArgs,
        cached: bool,
        cap_saved: f64,
    ) -> Result<()> {
        let block = score(inc, arm, args.timeout, args.tick_limit)?;
        let sign = block.sign;
        self.blocks += 1;
        self.sum += f64::from(sign);
        self.log_low += block.log_low;
        self.log_high += block.log_high;
        let cluster = self.groups.entry(family.to_owned()).or_default();
        cluster.0 += 1;
        cluster.1 += f64::from(sign);
        match sign {
            1 => self.wins += 1,
            -1 => self.losses += 1,
            _ => self.ties += 1,
        }
        self.incumbent_solved += usize::from(solved(inc));
        self.solved += usize::from(solved(arm));
        self.core += wall(arm)? + if cached { 0.0 } else { wall(inc)? };
        self.cache_saved += if cached { wall(inc)? } else { 0.0 };
        self.cap_saved += cap_saved;
        if args.tick_limit.is_some() {
            self.wall_timeouts += usize::from(inc["verdict"] == "timeout");
            self.wall_timeouts += usize::from(arm["verdict"] == "timeout");
        }
        Ok(())
    }

    /// The stopping rule, applied only at wave boundaries. Equivalence is checked first so
    /// that a practically negligible but significant difference is not called better/worse.
    fn decide(&mut self, args: &RaceArgs) {
        if self.decision.is_some() {
            return;
        }
        let (families, mean, se) = self.interval();
        if families < args.min_families.max(2) || self.wins + self.losses < args.min_nonties {
            return;
        }
        self.decision = if mean.abs() + 1.96 * se <= args.margin {
            Some("equivalent")
        } else if mean > args.z * se {
            Some("better")
        } else if mean < -args.z * se {
            Some("worse")
        } else {
            None
        };
        if self.decision.is_some() {
            self.decided_at = Some(self.blocks);
        }
    }
}

fn digest(salt: &str, text: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update((salt.len() as u64).to_le_bytes());
    h.update(salt.as_bytes());
    h.update(text.as_bytes());
    h.finalize().into()
}

fn families(path: Option<&Path>) -> Result<HashMap<String, String>> {
    let Some(path) = path else {
        return Ok(HashMap::new());
    };
    let mut lines = BufReader::new(File::open(path)?).lines();
    let header = lines.next().ok_or("empty set TSV")??;
    let fields: Vec<_> = header.split('\t').collect();
    let sha = fields.iter().position(|s| *s == "sha256").ok_or("set TSV lacks sha256")?;
    let hash = fields.iter().position(|s| *s == "hash");
    let family = fields.iter().position(|s| *s == "family").ok_or("set TSV lacks family")?;
    let mut map = HashMap::new();
    for line in lines {
        let line = line?;
        let row: Vec<_> = line.split('\t').collect();
        let (Some(s), Some(f)) = (row.get(sha), row.get(family)) else {
            return Err("malformed set TSV".into());
        };
        if s.is_empty() || f.is_empty() || map.insert((*s).to_owned(), (*f).to_owned()).is_some() {
            return Err("invalid or duplicate set TSV sha256".into());
        }
        if let Some(hash) = hash {
            let key = row.get(hash).filter(|s| !s.is_empty()).ok_or("invalid set TSV hash")?;
            if map.insert((*key).to_owned(), (*f).to_owned()).is_some() {
                return Err("duplicate set TSV hash".into());
            }
        }
    }
    Ok(map)
}

fn family_for(sha: &str, path: Option<&Path>, map: &HashMap<String, String>, has_set: bool) -> Result<String> {
    let file_hash = path.and_then(Path::file_name).and_then(|s| s.to_str()).and_then(|s| s.split('.').next());
    match map.get(sha).or_else(|| file_hash.and_then(|hash| map.get(hash))) {
        Some(f) => Ok(f.clone()),
        None if !has_set => Ok(sha.to_owned()),
        None => Err(format!("instance {sha} missing from set TSV").into()),
    }
}

fn order(blocks: Vec<Block>, salt: &str, max: Option<usize>) -> Vec<Block> {
    let mut groups = BTreeMap::<String, VecDeque<Block>>::new();
    for block in blocks {
        groups.entry(block.family.clone()).or_default().push_back(block);
    }
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_by_key(|(f, _)| digest(salt, f));
    for (_, blocks) in &mut groups {
        blocks.make_contiguous().sort_by_key(|b| (digest(salt, &b.sha), b.seed));
    }
    let mut result = Vec::new();
    loop {
        let mut found = false;
        for (_, blocks) in &mut groups {
            if let Some(b) = blocks.pop_front() {
                result.push(b);
                found = true;
                if max.is_some_and(|n| result.len() >= n) {
                    return result;
                }
            }
        }
        if !found {
            return result;
        }
    }
}

fn records(files: &[PathBuf]) -> Result<Vec<Value>> {
    let mut result = Vec::new();
    for path in files {
        for line in BufReader::new(File::open(path)?).lines() {
            let line = line?;
            if !line.trim().is_empty() {
                result.push(serde_json::from_str(&line)?);
            }
        }
    }
    Ok(result)
}
fn text<'a>(record: &'a Value, pointer: &str) -> Result<&'a str> {
    record.pointer(pointer).and_then(Value::as_str).ok_or_else(|| format!("missing {pointer}").into())
}
fn append(file: &mut File, record: &Value) -> Result<()> {
    serde_json::to_writer(&mut *file, record)?;
    writeln!(file)?;
    Ok(())
}

fn replay_blocks(args: &RaceArgs, family_map: &HashMap<String, String>) -> Result<(Vec<Block>, Vec<String>)> {
    let mut blocks = BTreeMap::<(String, usize), Block>::new();
    let mut names = HashSet::new();
    for record in records(&args.replay)? {
        let name = text(&record, "/solver/name")?.to_owned();
        let sha = text(&record, "/instance/sha256")?.to_owned();
        let seed = record["repeat"].as_u64().ok_or("missing repeat")? as usize;
        let recorded_timeout = record["timeout_seconds"].as_f64().ok_or("missing timeout_seconds")?;
        if recorded_timeout < args.timeout {
            return Err("replay recording timeout shorter than requested timeout".into());
        }
        if args.tick_limit.is_some_and(|n| record["tick_limit"].as_u64().is_some_and(|recorded| recorded < n)) {
            return Err("replay recording tick limit shorter than requested limit".into());
        }
        names.insert(name.clone());
        let key = (sha.clone(), seed);
        let path = record.pointer("/instance/path").and_then(Value::as_str).map(Path::new);
        let family = family_for(&sha, path, family_map, args.set.is_some())?;
        let block =
            blocks.entry(key).or_insert_with(|| Block { sha, family, seed, path: None, records: HashMap::new() });
        if block.records.insert(name, record).is_some() {
            return Err("duplicate replay arm/instance/seed".into());
        }
    }
    let mut selected: Vec<String> = if args.arm.is_empty() {
        names.iter().cloned().collect()
    } else {
        args.arm.iter().map(|a| a.split('=').next().unwrap_or(a).to_owned()).collect()
    };
    selected.sort();
    if selected.windows(2).any(|w| w[0] == w[1]) || selected.iter().any(|name| !names.contains(name)) {
        return Err("duplicate or unknown replay arm".into());
    }
    if !selected.contains(&args.incumbent) {
        return Err("incumbent missing from replay arms".into());
    }
    selected.retain(|n| n != &args.incumbent);
    if selected.is_empty() {
        return Err("race requires at least one challenger".into());
    }
    Ok((order(blocks.into_values().collect(), &args.salt, args.max_instances), selected))
}

// Truncate a recording at a simulated timeout. Only an observed solve at or before
// the deadline can be retained; anything else has the same timeout penalty.
fn truncate(record: &Value, limit: f64) -> Result<(Value, f64)> {
    let mut result = record.clone();
    let elapsed = wall(record)?;
    let spent = elapsed.min(limit);
    if elapsed > limit || !solved(record) && record["verdict"] == "timeout" {
        result["verdict"] = json!("timeout");
        result["wall_seconds"] = json!(spent);
    }
    Ok((result, spent))
}

fn capped_limit(args: &RaceArgs, inc: &Value) -> Result<f64> {
    if let Some(ticks) = args.tick_limit {
        let full = ticks as f64;
        let min = args.cap_min_ticks.unwrap_or(ticks.div_ceil(4)) as f64;
        let elapsed = if solved(inc) { inc["work_ticks"].as_u64().ok_or("missing work_ticks")? as f64 } else { full };
        Ok(full.min((args.cap_factor * elapsed).max(min)).ceil())
    } else {
        Ok(if solved(inc) { args.timeout.min((args.cap_factor * wall(inc)?).max(args.cap_min)) } else { args.timeout })
    }
}

fn truncate_ticks(record: &Value, limit: f64) -> Result<(Value, f64)> {
    let mut result = record.clone();
    if record["verdict"] == "timeout" && record["work_ticks"].is_null() {
        return Ok((record.clone(), 0.0));
    }
    let elapsed = record["work_ticks"].as_u64().ok_or("missing work_ticks")? as f64;
    let spent = elapsed.min(limit);
    let recorded_limit = record["tick_limit"].as_u64().ok_or("missing tick_limit")? as f64;
    if elapsed > limit && limit < recorded_limit {
        result["verdict"] = json!("unknown");
        result["work_ticks"] = json!(spent as u64);
    }
    Ok((result, spent))
}

fn report(stats: &BTreeMap<String, Stats>) {
    println!(
        "| Arm | Blocks | Families | W/L/T | Net wins/block (95% CI) | Mean log-ratio [capped as unsolved, at cap] | Decision | Solved (arm/inc) | Core-s spent | Cap saved (s or ticks) | Cache saved |"
    );
    println!("|---|---:|---:|---:|---:|---:|---|---:|---:|---:|---:|");
    for (name, s) in stats {
        let (families, mean, se) = s.interval();
        let n = s.blocks.max(1) as f64;
        println!(
            "| {} | {} | {} | {}/{}/{} | {:.4} [{:.4}, {:.4}] | [{:.4}, {:.4}] | {} | {}/{} | {:.1} | {:.1} | {:.1} |",
            name.replace('|', "\\|"),
            s.blocks,
            families,
            s.wins,
            s.losses,
            s.ties,
            mean,
            mean - 1.96 * se,
            mean + 1.96 * se,
            s.log_low / n,
            s.log_high / n,
            s.decision.map_or("undecided".to_owned(), |d| format!("{d} @{}", s.decided_at.unwrap_or(0))),
            s.solved,
            s.incumbent_solved,
            s.core,
            s.cap_saved,
            s.cache_saved
        );
        if s.wall_timeouts > 0 {
            eprintln!("warning: {}: {} wall timeouts in tick mode", name, s.wall_timeouts);
        }
    }
}

fn simulate_replay(args: &RaceArgs, family_map: &HashMap<String, String>) -> Result<BTreeMap<String, Stats>> {
    let (blocks, names) = replay_blocks(args, family_map)?;
    let mut stats: BTreeMap<String, Stats> = names.into_iter().map(|n| (n, Stats::default())).collect();
    let mut out = args.out.as_ref().map(|p| OpenOptions::new().create(true).append(true).open(p)).transpose()?;
    let mut observed = 0;
    for (index, block) in blocks.iter().enumerate() {
        if stats.values().all(|s| s.decision.is_some()) {
            break;
        }
        let original_inc = block.records.get(&args.incumbent).ok_or("replay block missing incumbent")?;
        let full_limit = args.tick_limit.map_or(args.timeout, |n| n as f64);
        let (mut inc, _) = if args.tick_limit.is_some() {
            truncate_ticks(original_inc, full_limit)?
        } else {
            truncate(original_inc, full_limit)?
        };
        if args.tick_limit.is_some() && original_inc["tick_limit"].as_u64().is_some_and(|n| n as f64 != full_limit) {
            inc["race_extrapolated"] = json!(true);
        }
        inc["race"] = json!({"block":index,"capped":false,"role":"incumbent","cached":false});
        let limit = capped_limit(args, &inc)?;
        let mut wrote_inc = false;
        for (name, stat) in &mut stats {
            if stat.decision.is_some() {
                continue;
            }
            let original = block.records.get(name).ok_or("replay block missing challenger")?;
            if args.tick_limit.is_none() && original["launch_glibc_tunables"] != original_inc["launch_glibc_tunables"] {
                return Err("replay pairs wall times recorded under different GLIBC_TUNABLES".into());
            }
            let (mut arm, spent) =
                if args.tick_limit.is_some() { truncate_ticks(original, limit)? } else { truncate(original, limit)? };
            if args.tick_limit.is_some() && original["tick_limit"].as_u64().is_some_and(|n| n as f64 != limit) {
                arm["race_extrapolated"] = json!(true);
            }
            let capped = limit < full_limit
                && if args.tick_limit.is_some() {
                    arm["verdict"] == "unknown" && spent >= limit
                } else {
                    arm["verdict"] == "timeout"
                };
            arm["race"] = json!({"block":index,"capped":capped,"cap":limit,"role":"challenger","cached":false});
            let full = if args.tick_limit.is_some() {
                original["work_ticks"].as_u64().map_or(0.0, |ticks| ticks as f64)
            } else {
                wall(original)?
            }
            .min(full_limit);
            stat.observe(&block.family, &inc, &arm, args, false, (full - spent).max(0.0))?;
            if let Some(file) = &mut out {
                if !wrote_inc {
                    append(file, &inc)?;
                    wrote_inc = true;
                }
                append(file, &arm)?;
            }
        }
        observed += 1;
        if observed % args.wave == 0 {
            stats.values_mut().for_each(|s| s.decide(args));
        }
    }
    stats.values_mut().for_each(|s| s.decide(args));
    Ok(stats)
}

fn run_replay(args: &RaceArgs, family_map: &HashMap<String, String>) -> Result<()> {
    report(&simulate_replay(args, family_map)?);
    Ok(())
}

struct Work {
    index: usize,
    block: Block,
    active: Vec<usize>,
    cached: Option<Value>,
}
struct Completed {
    work: Work,
    inc: Value,
    arms: Vec<(usize, Value, f64)>,
}

fn live_block(args: &RaceArgs, solvers: &[Solver], work: Work, meta: &Value) -> Result<Completed> {
    let instance = load_instance(work.block.path.as_ref().ok_or("missing instance path")?, &args.cache_dir)?;
    if instance.hash != work.block.sha {
        return Err("instance changed during race".into());
    }
    let temp = tempfile::Builder::new().prefix("sat-race-").tempdir()?;
    let mut run_args = RunArgs {
        solver: vec![],
        instances: vec![],
        timeout: args.timeout,
        tick_limit: args.tick_limit,
        out: PathBuf::new(),
        jobs: args.jobs,
        proof_check: false,
        proof_timeout: 60,
        drat_trim: PathBuf::from("tools/bin/drat-trim"),
        keep_proofs: false,
        repeat: work.block.seed + 1,
        tag: Some("race".into()),
        stat: Vec::new(),
        cache_dir: Some(args.cache_dir.clone()),
        no_huge_pages: false,
    };
    let mut inc = work
        .cached
        .clone()
        .unwrap_or_else(|| run_one(&run_args, &solvers[0], &instance, work.block.seed, temp.path(), meta));
    inc["solver"]["name"] = json!(solvers[0].name);
    inc["race"] = json!({"block":work.index,"capped":false,"role":"incumbent","cached":work.cached.is_some()});
    let limit = capped_limit(args, &inc)?;
    let mut arms = Vec::new();
    for &arm in &work.active {
        if args.tick_limit.is_some() {
            run_args.tick_limit = Some(limit as u64);
        } else {
            run_args.timeout = limit;
        }
        let mut record = run_one(&run_args, &solvers[arm], &instance, work.block.seed, temp.path(), meta);
        let full = args.tick_limit.map_or(args.timeout, |n| n as f64);
        let capped = limit < full
            && if args.tick_limit.is_some() {
                record["verdict"] == "unknown"
                    && record["work_ticks"].as_u64().is_some_and(|ticks| ticks as f64 >= limit)
            } else {
                record["verdict"] == "timeout"
            };
        record["race"] = json!({"block":work.index,"capped":capped,"cap":limit,"role":"challenger","cached":false});
        let saved = if capped { full - limit } else { 0.0 };
        arms.push((arm, record, saved));
    }
    Ok(Completed { work, inc, arms })
}

/// Identifies an incumbent run for reuse. A race starts its solvers with the default launch
/// environment, and wall times under different `GLIBC_TUNABLES` are not comparable, so the
/// environment is part of the key.
fn cache_key(solver: &Solver, sha: &str, seed: usize, timeout: f64, jobs: usize, ticks: Option<u64>) -> String {
    let tunables = launch_tunables(false);
    format!("{}\n{}\n{}\n{}\n{}\n{}\n{:?}\n{}", solver.hash, solver.template, sha, seed, timeout, jobs, ticks, tunables)
}

/// The key under which a cached record can be reused, in the format of [`cache_key`]. Records
/// that do not say how their solver was started (written before `launch_glibc_tunables`
/// existed) have none.
fn recorded_cache_key(record: &Value) -> Option<String> {
    let hash = text(record, "/solver/sha256").ok()?;
    let template = text(record, "/solver/command").ok()?;
    let sha = text(record, "/instance/sha256").ok()?;
    let seed = record["repeat"].as_u64()?;
    let timeout = record["timeout_seconds"].as_f64()?;
    let jobs = record["jobs"].as_u64()?;
    let ticks = record["tick_limit"].as_u64();
    let tunables = record["launch_glibc_tunables"].as_str()?;
    Some(format!("{hash}\n{template}\n{sha}\n{seed}\n{timeout}\n{jobs}\n{ticks:?}\n{tunables}"))
}
fn run_live(args: &RaceArgs, family_map: &HashMap<String, String>) -> Result<()> {
    if args.instances.is_empty() || args.out.is_none() {
        return Err("live races require --instances and --out".into());
    }
    check_tunables()?;
    let mut solvers = solvers(&args.arm)?;
    let pos = solvers.iter().position(|s| s.name == args.incumbent).ok_or("incumbent must be an arm")?;
    solvers.swap(0, pos);
    if args.tick_limit.is_some() && solvers.iter().any(|solver| !solver.template.contains("{ticks}")) {
        return Err("tick races require {ticks} in every arm command".into());
    }
    if solvers.len() < 2 || solvers.iter().map(|s| &s.name).collect::<HashSet<_>>().len() != solvers.len() {
        return Err("at least two uniquely named arms required".into());
    }
    fs::create_dir_all(&args.cache_dir)?;
    let excluded = vec![fs::canonicalize(&args.cache_dir)?];
    let mut paths = Vec::new();
    for path in &args.instances {
        discover(path, &mut paths, &excluded)?;
    }
    paths.sort();
    paths.dedup();
    let mut blocks = Vec::new();
    for path in paths {
        let instance = load_instance(&path, &args.cache_dir)?;
        let family = family_for(&instance.hash, Some(&path), family_map, args.set.is_some())?;
        let hash = digest(&args.salt, &instance.hash);
        let seed = u32::from_le_bytes(hash[..4].try_into()?) as usize;
        blocks.push(Block { sha: instance.hash, family, seed, path: Some(path), records: HashMap::new() });
    }
    if blocks.is_empty() {
        return Err("no instances found".into());
    }
    let blocks = order(blocks, &args.salt, args.max_instances);
    let mut cache = HashMap::new();
    if let Some(path) = &args.cache
        && path.exists()
    {
        for r in records(std::slice::from_ref(path))? {
            if let Some(key) = recorded_cache_key(&r) {
                cache.insert(key, r);
            }
        }
    }
    let mut cache_file =
        args.cache.as_ref().map(|p| OpenOptions::new().create(true).append(true).open(p)).transpose()?;
    let mut out = OpenOptions::new().create(true).append(true).open(args.out.as_ref().unwrap())?;
    let meta = metadata();
    let mut stats: Vec<Stats> = (0..solvers.len()).map(|_| Stats::default()).collect();
    thread::scope(|scope| -> Result<()> {
        let (send_work, receive_work) = mpsc::channel::<Work>();
        let receive_work = Arc::new(Mutex::new(receive_work));
        let (send_done, receive_done) = mpsc::channel::<Result<Completed>>();
        for _ in 0..args.jobs.min(blocks.len()) {
            let receive_work = Arc::clone(&receive_work);
            let send_done = send_done.clone();
            let solvers = &solvers;
            let meta = &meta;
            scope.spawn(move || {
                loop {
                    let Ok(work) = receive_work.lock().unwrap().recv() else {
                        break;
                    };
                    if send_done.send(live_block(args, solvers, work, meta)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(send_done);
        let mut next = 0;
        let mut in_flight = 0;
        // Observation follows the fixed random block order, never completion order: fast
        // blocks finish first, and letting them drive decisions biases races toward easy
        // instances. Completed blocks wait here until all earlier blocks are observed.
        let mut pending: BTreeMap<usize, Completed> = BTreeMap::new();
        let mut observed = 0;
        loop {
            while in_flight < args.jobs && next < blocks.len() {
                let active: Vec<_> = (1..solvers.len()).filter(|&i| stats[i].decision.is_none()).collect();
                if active.is_empty() {
                    break;
                }
                let block = blocks[next].clone();
                let key = cache_key(&solvers[0], &block.sha, block.seed, args.timeout, args.jobs, args.tick_limit);
                let cached = cache.get(&key).cloned();
                send_work.send(Work { index: next, block, active, cached })?;
                next += 1;
                in_flight += 1;
            }
            if in_flight == 0 {
                break;
            }
            let completed = receive_done.recv()??;
            in_flight -= 1;
            append(&mut out, &completed.inc)?;
            if completed.work.cached.is_none() {
                let key = cache_key(
                    &solvers[0],
                    &completed.work.block.sha,
                    completed.work.block.seed,
                    args.timeout,
                    args.jobs,
                    args.tick_limit,
                );
                cache.insert(key, completed.inc.clone());
                if let Some(file) = &mut cache_file {
                    append(file, &completed.inc)?;
                }
            }
            for (_, record, _) in &completed.arms {
                append(&mut out, record)?;
            }
            pending.insert(completed.work.index, completed);
            while let Some(done) = pending.remove(&observed) {
                let cached = done.work.cached.is_some();
                for (index, record, saved) in done.arms {
                    if stats[index].decision.is_none() {
                        stats[index].observe(&done.work.block.family, &done.inc, &record, args, cached, saved)?;
                    }
                }
                observed += 1;
                if observed % args.wave == 0 {
                    stats.iter_mut().for_each(|s| s.decide(args));
                }
            }
        }
        stats.iter_mut().for_each(|s| s.decide(args));
        drop(send_work);
        Ok(())
    })?;
    let stats = solvers.into_iter().zip(stats).skip(1).map(|(s, v)| (s.name, v)).collect();
    report(&stats);
    Ok(())
}

pub fn race(args: RaceArgs) -> Result<()> {
    if args.jobs == 0
        || args.wave == 0
        || args.min_families == 0
        || args.max_instances == Some(0)
        || args.tick_limit == Some(0)
        || args.tick_limit.is_some_and(|limit| {
            let minimum = args.cap_min_ticks.unwrap_or(limit.div_ceil(4)) as f64;
            minimum < (limit as f64 / 20.0) * args.cap_factor / (args.cap_factor - 1.0)
        })
        || !args.timeout.is_finite()
        || args.timeout <= 0.0
        || !args.margin.is_finite()
        || args.margin < 0.0
        || !args.z.is_finite()
        || args.z <= 0.0
        || !args.cap_factor.is_finite()
        || args.cap_factor < 1.1
        || !args.cap_min.is_finite()
        || args.cap_min < args.cap_factor / (args.cap_factor - 1.0)
    {
        return Err("invalid race options: capping must preserve the 10%/1s sign-tie window".into());
    }
    let map = families(args.set.as_deref())?;
    if args.replay.is_empty() { run_live(&args, &map) } else { run_replay(&args, &map) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tick_replay_preserves_verdict_at_recorded_limit() {
        let record = json!({"verdict":"unsat_unchecked","work_ticks":7,"tick_limit":1});
        assert_eq!(truncate_ticks(&record, 1.0).unwrap().0["verdict"], "unsat_unchecked");
        let record = json!({"verdict":"unsat_unchecked","work_ticks":7,"tick_limit":10});
        assert_eq!(truncate_ticks(&record, 1.0).unwrap().0["verdict"], "unknown");
    }
    #[test]
    fn replay_rejects_missing_pairs() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        for (instance, name) in [("x", "base"), ("x", "new"), ("y", "base")] {
            writeln!(file, "{}", json!({"solver":{"name":name},"instance":{"sha256":instance},"repeat":0,"verdict":"sat_verified","wall_seconds":1,"timeout_seconds":20})).unwrap();
        }
        let args = RaceArgs::try_parse_from([
            "race",
            "--incumbent",
            "base",
            "--replay",
            file.path().to_str().unwrap(),
            "--timeout",
            "20",
        ])
        .unwrap();
        assert!(simulate_replay(&args, &HashMap::new()).is_err());
    }
    #[test]
    fn family_set_matches_compressed_instance_name() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        writeln!(file, "hash\tsha256\tfamily\nabc\tcompressed-sha\tfamily-one").unwrap();
        let map = families(Some(file.path())).unwrap();
        assert_eq!(
            family_for("plain-sha", Some(Path::new("/instances/abc.cnf.xz")), &map, true).unwrap(),
            "family-one"
        );
    }
    #[test]
    fn capping_preserves_sign() {
        for i in 1..200 {
            let x = i as f64 / 10.0;
            let inc = json!({"verdict":"sat_verified","wall_seconds":x});
            let cap = (2.0 * x).max(5.0);
            for j in 1..400 {
                let y = j as f64 / 10.0;
                let arm = json!({"verdict":"sat_verified","wall_seconds":y});
                if y > cap {
                    let (mut capped, _) = truncate(&arm, cap).unwrap();
                    capped["race"] = json!({"capped": true});
                    let full = score(&inc, &arm, 100.0, None).unwrap();
                    let capped = score(&inc, &capped, 100.0, None).unwrap();
                    assert_eq!(full.sign, capped.sign);
                    // The uncapped run's log-ratio lies between the capped bounds.
                    assert_eq!(full.log_low, full.log_high);
                    assert!(capped.log_low <= full.log_low && full.log_low <= capped.log_high);
                    assert!(capped.log_high < 0.0);
                }
            }
        }
    }

    #[test]
    fn tick_capping_preserves_sign() {
        let inc = json!({"verdict":"sat_verified","work_ticks":100,"wall_seconds":8});
        let arm = json!({"verdict":"sat_verified","work_ticks":800,"wall_seconds":1});
        let censored = json!({"verdict":"unknown","work_ticks":205,"wall_seconds":3,"race":{"capped":true,"cap":200}});
        let full = score(&inc, &arm, 20.0, Some(1000)).unwrap();
        let capped = score(&inc, &censored, 20.0, Some(1000)).unwrap();
        assert_eq!(full.sign, capped.sign);
        assert!(capped.log_low <= full.log_low && full.log_low <= capped.log_high && capped.log_high < 0.0);
    }

    #[test]
    fn tick_replay_uses_work_not_wall() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        for i in 0..4 {
            for (name, ticks, wall) in [("base", 500, 1.0), ("fast", 100, 10.0)] {
                writeln!(file, "{}", json!({"solver":{"name":name},"instance":{"sha256":format!("{i:064x}")},"repeat":0,"verdict":"sat_verified","wall_seconds":wall,"work_ticks":ticks,"tick_limit":1000,"timeout_seconds":20.0})).unwrap();
            }
        }
        let args = RaceArgs::try_parse_from([
            "race",
            "--incumbent",
            "base",
            "--replay",
            file.path().to_str().unwrap(),
            "--tick-limit",
            "1000",
            "--min-families",
            "3",
            "--min-nonties",
            "3",
        ])
        .unwrap();
        let stats = simulate_replay(&args, &HashMap::new()).unwrap();
        assert_eq!(stats["fast"].decision, Some("better"));
    }
    #[test]
    fn tick_extrapolation_marks_both_roles() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let output = tempfile::NamedTempFile::new().unwrap();
        for name in ["base", "other"] {
            writeln!(file, "{}", json!({"solver":{"name":name},"instance":{"sha256":"x"},"repeat":0,"verdict":"sat_verified","wall_seconds":1.0,"work_ticks":5,"tick_limit":1000,"timeout_seconds":20.0})).unwrap();
        }
        let args = RaceArgs::try_parse_from([
            "race",
            "--incumbent",
            "base",
            "--replay",
            file.path().to_str().unwrap(),
            "--tick-limit",
            "100",
            "--out",
            output.path().to_str().unwrap(),
        ])
        .unwrap();
        simulate_replay(&args, &HashMap::new()).unwrap();
        let text = fs::read_to_string(output.path()).unwrap();
        let records: Vec<Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        assert_eq!(records.len(), 2);
        assert!(records.iter().all(|record| record["race_extrapolated"] == true));
    }
    #[test]
    fn replay_accepts_records_after_one_arm_stops() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let output = tempfile::NamedTempFile::new().unwrap();
        for i in 0..10 {
            for (name, time) in [("base", 10.0), ("fast", 2.0), ("same", 10.0)] {
                writeln!(file, "{}", json!({"solver":{"name":name},"instance":{"sha256":format!("{i:064x}")},"repeat":0,"verdict":"sat_verified","wall_seconds":time,"timeout_seconds":20.0})).unwrap();
            }
        }
        let make_args = |input: &Path, out: Option<&Path>| {
            let mut args = vec![
                "race",
                "--incumbent",
                "base",
                "--replay",
                input.to_str().unwrap(),
                "--min-families",
                "3",
                "--min-nonties",
                "3",
                "--wave",
                "1",
            ];
            if let Some(out) = out {
                args.extend(["--out", out.to_str().unwrap()]);
            }
            RaceArgs::try_parse_from(args).unwrap()
        };
        simulate_replay(&make_args(file.path(), Some(output.path())), &HashMap::new()).unwrap();
        let replay = simulate_replay(&make_args(output.path(), None), &HashMap::new()).unwrap();
        assert_eq!(replay["fast"].decision, Some("better"));
        assert_eq!(replay["same"].blocks, 10);
    }
    #[test]
    fn synthetic_replay_stops_on_clear_winner() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        for i in 0..10 {
            for (name, time) in [("base", 10.0), ("fast", 2.0)] {
                writeln!(file, "{}", json!({"solver":{"name":name},"instance":{"sha256":format!("{i:064x}")},"repeat":0,"verdict":"sat_verified","wall_seconds":time,"timeout_seconds":20.0})).unwrap();
            }
        }
        let args = RaceArgs::try_parse_from([
            "race",
            "--incumbent",
            "base",
            "--replay",
            file.path().to_str().unwrap(),
            "--min-families",
            "3",
            "--min-nonties",
            "3",
            "--wave",
            "1",
        ])
        .unwrap();
        let stats = simulate_replay(&args, &HashMap::new()).unwrap();
        let stat = &stats["fast"];
        assert_eq!(stat.decision, Some("better"));
        assert_eq!(stat.blocks, 3);
    }

    #[test]
    fn all_tie_prefix_is_not_equivalence() {
        // Identical arms tie on every block, so the estimated variance is zero; without a
        // minimum number of informative blocks this used to stop as "equivalent".
        let mut file = tempfile::NamedTempFile::new().unwrap();
        for i in 0..40 {
            for name in ["base", "same"] {
                writeln!(file, "{}", json!({"solver":{"name":name},"instance":{"sha256":format!("{i:064x}")},"repeat":0,"verdict":"sat_verified","wall_seconds":3.0,"timeout_seconds":20.0})).unwrap();
            }
        }
        let path = file.path().to_str().unwrap();
        let args =
            RaceArgs::try_parse_from(["race", "--incumbent", "base", "--replay", path, "--min-families", "3"]).unwrap();
        let stats = simulate_replay(&args, &HashMap::new()).unwrap();
        assert_eq!(stats["same"].decision, None);
        assert_eq!(stats["same"].blocks, 40);
    }
    #[test]
    fn cache_reuses_only_records_from_the_same_launch_environment() {
        let solver = &solvers(&["base=/bin/sh {input}".to_owned()]).unwrap()[0];
        let key = cache_key(solver, "abc", 3, 20.0, 13, None);
        let mut record = json!({
            "solver": {"sha256": solver.hash, "command": solver.template},
            "instance": {"sha256": "abc"},
            "repeat": 3, "timeout_seconds": 20.0, "jobs": 13, "tick_limit": null,
            "launch_glibc_tunables": launch_tunables(false),
        });
        assert_eq!(recorded_cache_key(&record), Some(key.clone()));
        record["launch_glibc_tunables"] = json!("another environment");
        assert_ne!(recorded_cache_key(&record), Some(key));
        // A record of the harness before the field existed ran without the tunable.
        record.as_object_mut().unwrap().remove("launch_glibc_tunables");
        assert_eq!(recorded_cache_key(&record), None);
    }
    #[test]
    fn wall_replay_rejects_pairs_from_different_launch_environments() {
        let write = |challenger: &str| {
            let mut file = tempfile::NamedTempFile::new().unwrap();
            for (name, tunables) in [("base", "glibc.malloc.hugetlb=1"), ("new", challenger)] {
                writeln!(file, "{}", json!({"solver":{"name":name},"instance":{"sha256":"x"},"repeat":0,"verdict":"sat_verified","wall_seconds":1,"timeout_seconds":20,"launch_glibc_tunables":tunables})).unwrap();
            }
            file
        };
        let replay = |file: &tempfile::NamedTempFile| {
            let path = file.path().to_str().unwrap();
            let args =
                RaceArgs::try_parse_from(["race", "--incumbent", "base", "--replay", path, "--timeout", "20"]).unwrap();
            simulate_replay(&args, &HashMap::new())
        };
        assert!(replay(&write("glibc.malloc.hugetlb=1")).is_ok());
        assert!(replay(&write("glibc.malloc.hugetlb=0")).is_err());
    }
}
