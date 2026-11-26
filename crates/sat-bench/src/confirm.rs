use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader};

#[derive(Parser)]
pub struct ConfirmArgs {
    #[arg(required = true)]
    files: Vec<PathBuf>,
    /// JSON preregistration containing incumbent/candidate identities, set, control, seeds, timeout and jobs.
    #[arg(long)]
    plan: PathBuf,
    #[arg(long)]
    incumbent: String,
    #[arg(long)]
    candidate: String,
    #[arg(long)]
    set: PathBuf,
    #[arg(long)]
    control: PathBuf,
    #[arg(long, default_value_t = 100.0)]
    timeout: f64,
    /// Expected number of seeds, numbered from zero.
    #[arg(long, default_value_t = 1)]
    repeat: u64,
    /// Expected worker count for every record.
    #[arg(long, default_value_t = 1)]
    jobs: u64,
    #[arg(long, default_value_t = 0.0228)]
    alpha: f64,
    #[arg(long, default_value_t = 99999)]
    draws: usize,
    #[arg(long, default_value_t = 927225)]
    rng_seed: u64,
}

struct InstanceInfo {
    family: String,
    result: String,
    cohort: usize,
    source_sha256: Option<String>,
}

fn manifest(path: &Path, cohort: usize, instances: &mut BTreeMap<String, InstanceInfo>) -> Result<()> {
    let text = fs::read_to_string(path)?;
    let mut lines = text.lines();
    let header: Vec<_> = lines.next().ok_or("empty manifest")?.split('\t').collect();
    let column = |name| header.iter().position(|s| *s == name).ok_or_else(|| format!("missing {name} column"));
    let (hash, family, result) = (column("hash")?, column("family")?, column("result")?);
    for (i, line) in lines.enumerate() {
        let fields: Vec<_> = line.split('\t').collect();
        let get = |index: usize| {
            fields
                .get(index)
                .copied()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("{}:{}: missing field", path.display(), i + 2))
        };
        let key = get(hash)?.to_owned();
        let source_sha256 = header
            .iter()
            .position(|s| *s == "sha256")
            .and_then(|index| fields.get(index))
            .filter(|s| !s.is_empty())
            .map(|s| (*s).to_owned());
        let info = InstanceInfo {
            family: get(family)?.to_owned(),
            result: get(result)?.to_ascii_uppercase(),
            cohort,
            source_sha256,
        };
        if !matches!(info.result.as_str(), "SAT" | "UNSAT") || instances.insert(key.clone(), info).is_some() {
            return Err(format!("{}:{}: invalid result or duplicate hash {key}", path.display(), i + 2).into());
        }
    }
    Ok(())
}

fn solved(v: &Value) -> bool {
    matches!(v["verdict"].as_str(), Some("sat_verified" | "unsat_unchecked" | "unsat_proof_verified"))
}

fn check_record(v: &Value, info: &InstanceInfo) -> Vec<String> {
    let mut errors = Vec::new();
    let verdict = v["verdict"].as_str().unwrap_or("missing");
    if !matches!(verdict, "sat_verified" | "unsat_unchecked" | "unsat_proof_verified" | "timeout" | "unknown") {
        errors.push(format!("invalid verdict {verdict}"));
    }
    if !v["error"].is_null() {
        errors.push(format!("error {}", v["error"]));
    }
    let status = v["claimed_status"].as_str();
    if solved(v) {
        let expected = if verdict == "sat_verified" { "SAT" } else { "UNSAT" };
        if status != Some(expected) || expected != info.result {
            errors.push(format!("status {:?} / verdict {verdict} disagrees with manifest {}", status, info.result));
        }
    } else if matches!(status, Some("SAT" | "UNSAT")) && status != Some(info.result.as_str()) {
        errors.push(format!("status {:?} disagrees with manifest {}", status, info.result));
    }
    if !v["wall_seconds"].as_f64().is_some_and(|x| x.is_finite() && x >= 0.0) {
        errors.push("invalid wall_seconds".into());
    }
    errors
}

fn statistic(groups: &[(usize, f64)]) -> (f64, f64, f64) {
    let n: usize = groups.iter().map(|g| g.0).sum();
    if n == 0 || groups.len() < 2 {
        return (f64::NAN, f64::NAN, f64::NAN);
    }
    let mean = groups.iter().map(|g| g.1).sum::<f64>() / n as f64;
    let variance = groups.iter().map(|(count, sum)| (sum - *count as f64 * mean).powi(2)).sum::<f64>();
    let se = (groups.len() as f64 / (groups.len() - 1) as f64 * variance).sqrt() / n as f64;
    let t = if se == 0.0 { if mean == 0.0 { 0.0 } else { mean.signum() * f64::INFINITY } } else { mean / se };
    (mean, se, t)
}

fn random(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e3779b97f4a7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}

fn p_value(groups: &[(usize, f64)], draws: usize, state: &mut u64) -> f64 {
    let observed = statistic(groups).2;
    // All-zero scores, or fewer than two families (no clustered SE), carry no evidence.
    if observed.is_nan() || groups.iter().all(|g| g.1 == 0.0) {
        return 1.0;
    }
    let mut flipped = groups.to_vec();
    let mut extreme = 0;
    for _ in 0..draws {
        for (dst, src) in flipped.iter_mut().zip(groups) {
            dst.1 = if random(state) & 1 == 0 { src.1 } else { -src.1 };
        }
        if statistic(&flipped).2 >= observed {
            extreme += 1;
        }
    }
    (extreme + 1) as f64 / (draws + 1) as f64
}

#[derive(Default)]
struct Cohort {
    blocks: usize,
    solves: [usize; 2],
    sat: [usize; 2],
    unsat: [usize; 2],
    par: [f64; 2],
    log_ratio: f64,
    matched: usize,
}
impl Cohort {
    fn ratio(&self) -> Option<f64> {
        (self.matched > 0).then(|| (self.log_ratio / self.matched as f64).exp())
    }
    fn observe(&mut self, a: &Value, b: &Value, timeout: f64) {
        self.blocks += 1;
        for (i, v) in [a, b].iter().enumerate() {
            if solved(v) {
                self.solves[i] += 1;
                if v["claimed_status"] == "SAT" {
                    self.sat[i] += 1;
                } else {
                    self.unsat[i] += 1;
                }
                self.par[i] += v["wall_seconds"].as_f64().unwrap();
            } else {
                self.par[i] += 2.0 * timeout;
            }
        }
        if solved(a) && solved(b) {
            self.matched += 1;
            self.log_ratio +=
                ((b["wall_seconds"].as_f64().unwrap() + 0.05) / (a["wall_seconds"].as_f64().unwrap() + 0.05)).ln();
        }
    }
}

pub fn confirm(args: ConfirmArgs) -> Result<bool> {
    if args.incumbent == args.candidate
        || !args.timeout.is_finite()
        || args.timeout <= 0.0
        || !(0.0..=1.0).contains(&args.alpha)
        || args.draws == 0
        || args.draws == usize::MAX
        || args.repeat == 0
        || args.jobs == 0
    {
        return Err("invalid arms, timeout, alpha, or draws".into());
    }
    let plan_bytes = fs::read(&args.plan)?;
    let plan: Value = serde_json::from_slice(&plan_bytes)?;
    let plan_digest = format!("{:x}", Sha256::digest(&plan_bytes));
    let plan_path = |key: &str| -> Result<PathBuf> {
        Ok(fs::canonicalize(plan[key].as_str().ok_or_else(|| format!("plan missing {key}"))?)?)
    };
    if plan_path("set")? != fs::canonicalize(&args.set)?
        || plan_path("control")? != fs::canonicalize(&args.control)?
        || plan["timeout"].as_f64() != Some(args.timeout)
        || plan["jobs"].as_u64() != Some(args.jobs)
        || plan["seeds"] != json!((0..args.repeat).collect::<Vec<_>>())
        || plan["incumbent"]["name"].as_str() != Some(args.incumbent.as_str())
        || plan["candidate"]["name"].as_str() != Some(args.candidate.as_str())
    {
        return Err("confirmation arguments do not match plan".into());
    }
    let identity = |arm: &str| -> Result<(&str, &str)> {
        let command = plan[arm]["command"].as_str().filter(|s| !s.is_empty()).ok_or("missing planned command")?;
        let digest = plan[arm]["sha256"].as_str().filter(|s| !s.is_empty()).ok_or("missing planned digest")?;
        Ok((command, digest))
    };
    let identities = [identity("incumbent")?, identity("candidate")?];
    let mut instances = BTreeMap::new();
    manifest(&args.set, 0, &mut instances)?;
    manifest(&args.control, 1, &mut instances)?;
    let mut issues = Vec::new();
    let mut records: BTreeMap<(String, u64, usize), Value> = BTreeMap::new();
    let repeats: BTreeSet<u64> = (0..args.repeat).collect();
    // Every record must come from the same launch environment (absent in old records).
    let mut launch_tunables: Option<Value> = None;
    for path in &args.files {
        for (line_no, line) in BufReader::new(fs::File::open(path)?).lines().enumerate() {
            let line = line?;
            let v: Value = match serde_json::from_str(&line) {
                Ok(v) => v,
                Err(e) => {
                    issues.push(format!("{}:{}: invalid JSON: {e}", path.display(), line_no + 1));
                    continue;
                }
            };
            let name = v["solver"]["name"].as_str().unwrap_or("");
            let arm = if name == args.incumbent {
                0
            } else if name == args.candidate {
                1
            } else {
                issues.push(format!("unexpected arm {name}"));
                continue;
            };
            let (command, digest) = identities[arm];
            if v["solver"]["command"].as_str() != Some(command) || v["solver"]["sha256"].as_str() != Some(digest) {
                issues.push(format!(
                    "{}:{}: {name}: solver command or digest differs from plan",
                    path.display(),
                    line_no + 1
                ));
            }
            let path_str = v["instance"]["path"].as_str().unwrap_or("");
            let input_sha = v["instance"]["sha256"].as_str().unwrap_or("");
            let source_sha = sha_file(Path::new(path_str)).ok();
            let matching: Vec<_> = instances
                .iter()
                .filter(|(hash, info)| {
                    input_sha == hash.as_str()
                        || info.source_sha256.as_deref().is_some_and(|sha| Some(sha) == source_sha.as_deref())
                })
                .collect();
            let [(hash, info)] = matching.as_slice() else {
                issues.push(format!("{}:{}: unexpected instance {path_str}", path.display(), line_no + 1));
                continue;
            };
            if source_sha.is_some() {
                match load_instance(Path::new(path_str), &std::env::temp_dir().join("sat-bench-confirm-cache")) {
                    Ok(instance) if instance.hash == input_sha => {}
                    _ => {
                        issues.push(format!("{hash} {name}: input digest does not match source"));
                        continue;
                    }
                }
            }
            let Some(repeat) = v["repeat"].as_u64() else {
                issues.push(format!("{hash} {name}: missing repeat"));
                continue;
            };
            if !repeats.contains(&repeat) {
                issues.push(format!("{hash} {name}: unexpected repeat {repeat}"));
                continue;
            }
            if v["timeout_seconds"].as_f64() != Some(args.timeout)
                || v["jobs"].as_u64() != Some(args.jobs)
                || !v["tick_limit"].is_null()
                || v.pointer("/race/capped").and_then(Value::as_bool) == Some(true)
            {
                issues.push(format!("{hash} repeat {repeat} {name}: unequal or invalid resources"));
            }
            let tunables = &v["launch_glibc_tunables"];
            if launch_tunables.get_or_insert_with(|| tunables.clone()) != tunables {
                issues.push(format!("{hash} repeat {repeat} {name}: GLIBC_TUNABLES differs between records"));
            }
            for error in check_record(&v, info) {
                issues.push(format!("{hash} repeat {repeat} {name}: {error}"));
            }
            let key = ((*hash).clone(), repeat, arm);
            match records.entry(key) {
                std::collections::btree_map::Entry::Occupied(_) => {
                    issues.push(format!("{hash} repeat {repeat} {name}: duplicate"));
                }
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(v);
                }
            }
        }
    }
    if repeats.is_empty() {
        issues.push("no repeats found".into());
    }
    let mut groups: BTreeMap<String, (usize, [f64; 2])> = BTreeMap::new();
    let mut flips: BTreeMap<String, [usize; 2]> = BTreeMap::new();
    let mut counts = [[0usize; 3]; 2];
    let mut cohorts = [Cohort::default(), Cohort::default()];
    for (hash, info) in &instances {
        for &repeat in &repeats {
            let a = records.get(&(hash.clone(), repeat, 0));
            let b = records.get(&(hash.clone(), repeat, 1));
            if a.is_none() {
                issues.push(format!("{hash} repeat {repeat} {}: missing", args.incumbent));
            }
            if b.is_none() {
                issues.push(format!("{hash} repeat {repeat} {}: missing", args.candidate));
            }
            let (Some(a), Some(b)) = (a, b) else { continue };
            if !check_record(a, info).is_empty() || !check_record(b, info).is_empty() {
                continue;
            }
            if matches!(
                (a["claimed_status"].as_str(), b["claimed_status"].as_str()),
                (Some("SAT"), Some("UNSAT")) | (Some("UNSAT"), Some("SAT"))
            ) {
                issues.push(format!("{hash} repeat {repeat}: arms disagree"));
                continue;
            }
            let (sa, sb) = (solved(a), solved(b));
            let sign =
                race::block_sign(sa, sb, a["wall_seconds"].as_f64().unwrap(), b["wall_seconds"].as_f64().unwrap(), 1.0);
            let coverage = i8::from(sb) - i8::from(sa);
            if info.cohort == 0 {
                let family_flips = flips.entry(info.family.clone()).or_default();
                if coverage > 0 {
                    family_flips[0] += 1;
                } else if coverage < 0 {
                    family_flips[1] += 1;
                }
                let group = groups.entry(info.family.clone()).or_default();
                group.0 += 1;
                for (i, score) in [sign, coverage].into_iter().enumerate() {
                    group.1[i] += f64::from(score);
                    counts[i][(1 - score) as usize] += 1;
                }
            }
            cohorts[info.cohort].observe(a, b, args.timeout);
        }
    }
    if groups.len() < 2 {
        issues.push("fewer than two families with valid paired blocks".into());
    }
    let mut state = args.rng_seed;
    let mut ps = [1.0; 2];
    println!("# Confirmation: {} vs {}\n", args.candidate, args.incumbent);
    println!("Plan SHA-256: {plan_digest}.\n");
    println!("Timeout {} s; alpha {}; draws {}; RNG seed {}.\n", args.timeout, args.alpha, args.draws, args.rng_seed);
    println!("| Endpoint | W/L/T | Mean | CR1 SE | t | p |\n|---|---:|---:|---:|---:|---:|");
    for i in 0..2 {
        let data: Vec<_> = groups.values().map(|(n, sums)| (*n, sums[i])).collect();
        let (mean, se, t) = statistic(&data);
        if groups.len() >= 2 {
            ps[i] = p_value(&data, args.draws, &mut state);
        }
        println!(
            "| {} | {}/{}/{} | {:.6} | {:.6} | {:.6} | {:.6} |",
            if i == 0 { "A overall" } else { "B coverage" },
            counts[i][0],
            counts[i][2],
            counts[i][1],
            mean,
            se,
            t,
            ps[i]
        );
    }
    let valid = issues.is_empty();
    let significance = ps[0].min(ps[1]) <= args.alpha / 2.0;
    let control_solves = cohorts[1].solves[1] >= cohorts[1].solves[0];
    let control_time = cohorts[1].ratio().is_some_and(|r| r <= 1.05);
    println!(
        "\n**Decision: {}** — integrity: {}; significance: {}; control solved: {}; control matched-time: {}.\n",
        if valid && significance && control_solves && control_time { "PROMOTE" } else { "DO NOT PROMOTE" },
        valid,
        significance,
        control_solves,
        control_time
    );
    println!(
        "| Cohort | Blocks | Solved incumbent/candidate | SAT incumbent/candidate | UNSAT incumbent/candidate | PAR-2 incumbent/candidate | Paired PAR-2 difference (inc−cand) | Matched ratio cand/inc (n) |\n|---|---:|---:|---:|---:|---:|---:|---:|"
    );
    for (name, c) in [(&args.set, &cohorts[0]), (&args.control, &cohorts[1])] {
        let n = c.blocks as f64;
        println!(
            "| {} | {} | {}/{} | {}/{} | {}/{} | {:.3}/{:.3} | {:.3} | {} ({}) |",
            name.display(),
            c.blocks,
            c.solves[0],
            c.solves[1],
            c.sat[0],
            c.sat[1],
            c.unsat[0],
            c.unsat[1],
            c.par[0] / n,
            c.par[1] / n,
            (c.par[0] - c.par[1]) / n,
            c.ratio().map_or_else(|| "N/A".into(), |r| format!("{r:.6}")),
            c.matched
        );
    }
    println!("\n| Family | Blocks | A net wins | B gains/losses |\n|---|---:|---:|---:|");
    for (family, (n, sums)) in &groups {
        let f = flips[family];
        println!("| {family} | {n} | {} | {}/{} |", sums[0], f[0], f[1]);
    }
    if !issues.is_empty() {
        println!("\n## Integrity failures\n");
        for issue in &issues {
            println!("- {issue}");
        }
    }
    Ok(!valid)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn write_plan(path: &Path, set: &Path, control: &Path) {
        fs::write(
            path,
            json!({
                "set":set, "control":control, "timeout":100, "jobs":1, "seeds":[0],
                "incumbent":{"name":"base","command":"base","sha256":"base"},
                "candidate":{"name":"candidate","command":"candidate","sha256":"candidate"}
            })
            .to_string(),
        )
        .unwrap();
    }
    #[test]
    fn randomization_and_cr1() {
        let positive = vec![(1, 1.0); 8];
        let (mean, se, t) = statistic(&positive);
        assert_eq!((mean, se, t), (1.0, 0.0, f64::INFINITY));
        let p = p_value(&positive, 99999, &mut 927225);
        assert!((0.002..0.006).contains(&p), "{p}");
        let symmetric = vec![(1, 1.0), (1, -1.0), (1, 1.0), (1, -1.0)];
        let p = p_value(&symmetric, 99999, &mut 1);
        assert!((0.65..0.72).contains(&p), "{p}");
        assert_eq!(p_value(&[(2, 0.0), (2, 0.0)], 99, &mut 1), 1.0);
        assert_eq!(p_value(&[(4, 4.0)], 99, &mut 1), 1.0);
    }
    #[test]
    fn invalid_records_are_rejected() {
        let info = InstanceInfo { family: "f".into(), result: "SAT".into(), cohort: 0, source_sha256: None };
        assert!(!check_record(&json!({"verdict":"crash", "wall_seconds":1.0}), &info).is_empty());
        assert!(
            !check_record(&json!({"verdict":"unsat_unchecked", "claimed_status":"UNSAT", "wall_seconds":1.0}), &info)
                .is_empty()
        );
        assert!(!check_record(&json!({"verdict":"timeout", "wall_seconds":1.0, "error":"bad"}), &info).is_empty());
    }
    #[test]
    fn incomplete_and_duplicate_blocks_fail_integrity() {
        let dir = tempfile::tempdir().unwrap();
        let set = dir.path().join("set.tsv");
        let control = dir.path().join("control.tsv");
        let file = dir.path().join("records.jsonl");
        fs::write(&set, "hash\tfamily\tresult\na\tone\tsat\nc\tthree\tsat\n").unwrap();
        fs::write(&control, "hash\tfamily\tresult\nb\ttwo\tsat\n").unwrap();
        let plan = dir.path().join("plan.json");
        write_plan(&plan, &set, &control);
        let record = |hash: &str, arm: &str| {
            json!({
                "instance": {"path": format!("{hash}.cnf.xz"), "sha256": hash}, "solver": {"name": arm, "command": arm, "sha256": arm},
                "repeat": 0, "verdict": "sat_verified", "claimed_status": "SAT",
                "wall_seconds": 1.0, "timeout_seconds":100, "jobs":1, "error": null,
                "launch_glibc_tunables": "glibc.malloc.hugetlb=1"
            })
        };
        let args = || ConfirmArgs {
            files: vec![file.clone()],
            plan: plan.clone(),
            incumbent: "base".into(),
            candidate: "candidate".into(),
            set: set.clone(),
            control: control.clone(),
            timeout: 100.0,
            repeat: 1,
            jobs: 1,
            alpha: 0.0228,
            draws: 9,
            rng_seed: 1,
        };
        let a = record("a", "base");
        let ac = record("a", "candidate");
        let b = record("b", "base");
        let bc = record("b", "candidate");
        let c = record("c", "base");
        let cc = record("c", "candidate");
        fs::write(&file, format!("{a}\n{ac}\n{b}\n{bc}\n{c}\n{cc}\n")).unwrap();
        assert!(!confirm(args()).unwrap());
        for field in ["command", "sha256"] {
            let mut changed = cc.clone();
            changed["solver"][field] = json!("different");
            fs::write(&file, format!("{a}\n{ac}\n{b}\n{bc}\n{c}\n{changed}\n")).unwrap();
            assert!(confirm(args()).unwrap());
        }
        for field in ["command", "sha256"] {
            let mut ac_changed = ac.clone();
            let mut bc_changed = bc.clone();
            let mut cc_changed = cc.clone();
            for record in [&mut ac_changed, &mut bc_changed, &mut cc_changed] {
                record["solver"][field] = json!("different");
            }
            fs::write(&file, format!("{a}\n{ac_changed}\n{b}\n{bc_changed}\n{c}\n{cc_changed}\n")).unwrap();
            assert!(confirm(args()).unwrap());
        }
        fs::write(&file, format!("{a}\n{ac}\n{b}\n{c}\n{cc}\n")).unwrap();
        assert!(confirm(args()).unwrap());
        fs::write(&file, format!("{a}\n{a}\n{ac}\n{b}\n{bc}\n{c}\n{cc}\n")).unwrap();
        assert!(confirm(args()).unwrap());
        // One run without huge pages among runs with them: wall times are not comparable.
        let mut other_environment = cc.clone();
        other_environment["launch_glibc_tunables"] = json!("glibc.malloc.hugetlb=0");
        fs::write(&file, format!("{a}\n{ac}\n{b}\n{bc}\n{c}\n{other_environment}\n")).unwrap();
        assert!(confirm(args()).unwrap());
        other_environment.as_object_mut().unwrap().remove("launch_glibc_tunables");
        fs::write(&file, format!("{a}\n{ac}\n{b}\n{bc}\n{c}\n{other_environment}\n")).unwrap();
        assert!(confirm(args()).unwrap());
    }
    #[test]
    fn review_fixtures_fail_integrity() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/review");
        let temp = tempfile::tempdir().unwrap();
        let plan = temp.path().join("plan.json");
        write_plan(&plan, &root.join("primary.tsv"), &root.join("control.tsv"));
        for file in ["only-controls-win.jsonl", "unequal-budgets.jsonl"] {
            let args = ConfirmArgs {
                files: vec![root.join(file)],
                plan: plan.clone(),
                incumbent: "base".into(),
                candidate: "candidate".into(),
                set: root.join("primary.tsv"),
                control: root.join("control.tsv"),
                timeout: 100.0,
                repeat: 1,
                jobs: 1,
                alpha: 0.0228,
                draws: 999,
                rng_seed: 1,
            };
            assert!(confirm(args).unwrap());
        }
    }
}
