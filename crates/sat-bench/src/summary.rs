use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum Status {
    Sat,
    Unsat,
}

impl Status {
    fn from_record(record: &Value) -> Option<Self> {
        match record.get("claimed_status").and_then(Value::as_str) {
            Some("SAT") => Some(Self::Sat),
            Some("UNSAT") => Some(Self::Unsat),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Verdict {
    Verified,
    Unchecked,
    TimeoutUnknown,
    Crash,
    Wrong,
}

fn verdict(record: &Value) -> Result<Verdict, Box<dyn Error>> {
    match record.get("verdict").and_then(Value::as_str) {
        Some("sat_verified" | "unsat_proof_verified") => Ok(Verdict::Verified),
        Some("unsat_unchecked" | "unsat_proof_inconclusive") => Ok(Verdict::Unchecked),
        Some("timeout" | "unknown") => Ok(Verdict::TimeoutUnknown),
        Some("crash") => Ok(Verdict::Crash),
        Some("sat_invalid_model" | "unsat_proof_failed" | "unsat_proof_missing" | "inconsistent") => Ok(Verdict::Wrong),
        other => Err(format!("unrecognized verdict: {other:?}").into()),
    }
}

struct Run {
    cohort_key: Option<String>,
    status: Option<Status>,
    verdict: Verdict,
    wall: Option<f64>,
    timeout: Option<f64>,
}

#[derive(Default)]
struct Instance {
    paths: BTreeSet<String>,
    claims: BTreeSet<Status>,
    trusted_statuses: BTreeSet<Status>,
    wrong: bool,
}

#[derive(Default)]
struct Summary {
    groups: BTreeMap<(String, String), Vec<Run>>,
    instances: BTreeMap<String, Instance>,
    manifest: Option<BTreeMap<String, Status>>,
    manifest_ids: BTreeMap<String, String>,
}

fn required_str<'a>(record: &'a Value, pointer: &str) -> Result<&'a str, Box<dyn Error>> {
    record.pointer(pointer).and_then(Value::as_str).ok_or_else(|| format!("missing or invalid {pointer}").into())
}

impl Summary {
    fn add(&mut self, record: &Value) -> Result<(), Box<dyn Error>> {
        let hash = required_str(record, "/instance/sha256")?.to_owned();
        let path = required_str(record, "/instance/path")?.to_owned();
        let solver = required_str(record, "/solver/name")?.to_owned();
        let tag = record.get("tag").and_then(Value::as_str).unwrap_or("").to_owned();
        let cohort_key = if let Some(manifest) = &self.manifest {
            let stem =
                Path::new(&path).file_name().and_then(|s| s.to_str()).and_then(|s| s.split('.').next()).unwrap_or("");
            let expected = if manifest.contains_key(&hash) { Some(&hash) } else { self.manifest_ids.get(stem) };
            let key = match super::sha_file(Path::new(&path)) {
                Ok(actual) => {
                    if expected.is_some_and(|key| *key != actual) {
                        return Err(format!("instance {path}: source digest differs from manifest").into());
                    }
                    manifest.contains_key(&actual).then_some(actual)
                }
                Err(_) => {
                    if expected.is_some() {
                        eprintln!("warning: {path}: source unreadable; matching archived record by identifier");
                    }
                    expected.cloned()
                }
            };
            Some(key.ok_or_else(|| format!("instance {path} ({hash}) not found in manifest"))?)
        } else {
            None
        };
        let status = Status::from_record(record);
        let mut verdict = verdict(record)?;
        if matches!(verdict, Verdict::Verified | Verdict::Unchecked)
            && cohort_key
                .as_ref()
                .and_then(|key| self.manifest.as_ref()?.get(key))
                .is_some_and(|expected| Some(*expected) != status)
        {
            verdict = Verdict::Wrong;
        }
        let instance = self.instances.entry(hash.clone()).or_default();
        instance.paths.insert(path);
        if let Some(status) = status {
            instance.claims.insert(status);
        }
        match record.get("verdict").and_then(Value::as_str) {
            Some("sat_verified") => {
                instance.trusted_statuses.insert(Status::Sat);
            }
            Some("unsat_proof_verified" | "unsat_unchecked" | "unsat_proof_inconclusive") => {
                instance.trusted_statuses.insert(Status::Unsat);
            }
            _ => {}
        }
        instance.wrong |= verdict == Verdict::Wrong;
        self.groups.entry((solver, tag)).or_default().push(Run {
            cohort_key,
            status,
            verdict,
            wall: record.get("wall_seconds").and_then(Value::as_f64),
            timeout: record.get("timeout_seconds").and_then(Value::as_f64),
        });
        Ok(())
    }

    fn has_issues(&self) -> bool {
        self.instances.values().any(|instance| instance.wrong || instance.claims.len() > 1)
    }

    fn par2(&self, runs: &[Run], category: Option<Status>, timeout: Option<f64>) -> Option<f64> {
        let mut sum = 0.0;
        let mut count = 0;
        if category.is_some() {
            let manifest = self.manifest.as_ref()?;
            let mut counts = BTreeMap::new();
            for run in runs {
                let key = run.cohort_key.as_ref()?;
                *counts.entry(key).or_insert(0usize) += 1;
            }
            if counts.len() != manifest.len()
                || counts.values().any(|n| *n != counts.values().next().copied().unwrap_or(0))
            {
                return None;
            }
        }
        for run in runs {
            if let Some(category) = category {
                let status = self.manifest.as_ref()?.get(run.cohort_key.as_ref()?)?;
                if *status != category {
                    continue;
                }
            }
            let solved = matches!(run.verdict, Verdict::Verified | Verdict::Unchecked);
            let seconds = if solved { run.wall? } else { 2.0 * timeout.or(run.timeout)? };
            if !seconds.is_finite() || seconds < 0.0 {
                return None;
            }
            sum += seconds;
            count += 1;
        }
        (count != 0).then(|| sum / f64::from(count))
    }

    fn print(&self, timeout: Option<f64>) {
        println!(
            "| Solver | Tag | Runs | Solved verified | Solved unchecked | SAT | UNSAT | Timeout/unknown | Crashes | Wrong | PAR-2 all (s) | PAR-2 SAT (s) | PAR-2 UNSAT (s) |"
        );
        println!("| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |");
        for ((solver, tag), runs) in &self.groups {
            let count = |predicate: &dyn Fn(&Run) -> bool| runs.iter().filter(|run| predicate(run)).count();
            let solved = |run: &Run| matches!(run.verdict, Verdict::Verified | Verdict::Unchecked);
            let format_par = |category: Option<Status>| {
                if category.is_some() && self.manifest.is_none() {
                    return "n/a (no manifest)".to_owned();
                }
                self.par2(runs, category, timeout).map_or_else(|| "n/a".to_owned(), |value| format!("{value:.2}"))
            };
            println!(
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                escape(solver),
                escape(tag),
                runs.len(),
                count(&|r| r.verdict == Verdict::Verified),
                count(&|r| r.verdict == Verdict::Unchecked),
                count(&|r| solved(r) && r.status == Some(Status::Sat)),
                count(&|r| solved(r) && r.status == Some(Status::Unsat)),
                count(&|r| r.verdict == Verdict::TimeoutUnknown),
                count(&|r| r.verdict == Verdict::Crash),
                count(&|r| r.verdict == Verdict::Wrong),
                format_par(None),
                format_par(Some(Status::Sat)),
                format_par(Some(Status::Unsat))
            );
        }
        println!("\n## Disagreements\n");
        if !self.has_issues() {
            println!("None.");
        } else {
            for (hash, instance) in &self.instances {
                if instance.wrong || instance.claims.len() > 1 {
                    let mut reasons = Vec::new();
                    if instance.claims.len() > 1 {
                        reasons.push("SAT and UNSAT claims");
                    }
                    if instance.wrong {
                        reasons.push("wrong verdict");
                    }
                    println!(
                        "- `{}` ({}): {}",
                        escape(hash),
                        instance.paths.iter().map(|path| escape(path)).collect::<Vec<_>>().join(", "),
                        reasons.join(", ")
                    );
                }
            }
        }
    }
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('|', "\\|").replace(['\r', '\n'], " ")
}

/// Print a Markdown summary and return whether wrong results or disagreements occurred.
pub fn summarize(files: &[PathBuf], timeout: Option<f64>, manifest: Option<&Path>) -> Result<bool, Box<dyn Error>> {
    if timeout.is_some_and(|value| !value.is_finite() || value <= 0.0) {
        return Err("timeout must be a positive finite number".into());
    }
    let mut summary = Summary::default();
    if let Some(path) = manifest {
        let text = std::fs::read_to_string(path)?;
        let mut lines = text.lines();
        let header: Vec<_> = lines.next().ok_or("empty manifest")?.split('\t').collect();
        let column = |name| header.iter().position(|x| *x == name).ok_or_else(|| format!("missing {name} column"));
        let (id, sha, result) = (column("hash")?, column("sha256")?, column("result")?);
        let mut entries = BTreeMap::new();
        for line in lines {
            let fields: Vec<_> = line.split('\t').collect();
            let key = fields.get(sha).ok_or("missing sha256")?.to_string();
            let identifier = fields.get(id).ok_or("missing hash")?.to_string();
            if identifier.is_empty() || summary.manifest_ids.insert(identifier, key.clone()).is_some() {
                return Err("empty or duplicate manifest hash".into());
            }
            let status = match fields.get(result).map(|s| s.to_ascii_uppercase()).as_deref() {
                Some("SAT") => Status::Sat,
                Some("UNSAT") => Status::Unsat,
                _ => return Err("invalid manifest result".into()),
            };
            if key.is_empty() || entries.insert(key, status).is_some() {
                return Err("empty or duplicate manifest sha256".into());
            }
        }
        if entries.is_empty() {
            return Err("empty manifest cohort".into());
        }
        summary.manifest = Some(entries);
    }
    for path in files {
        for (index, line) in BufReader::new(File::open(path)?).lines().enumerate() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let record: Value =
                serde_json::from_str(&line).map_err(|error| format!("{}:{}: {error}", path.display(), index + 1))?;
            summary.add(&record).map_err(|error| format!("{}:{}: {error}", path.display(), index + 1))?;
        }
    }
    summary.print(timeout);
    Ok(summary.has_issues())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn record(hash: &str, solver: &str, status: Option<&str>, verdict: &str, wall: f64, timeout: f64) -> Value {
        json!({"instance": {"sha256": hash, "path": hash}, "solver": {"name": solver},
            "tag": "test", "claimed_status": status, "verdict": verdict,
            "wall_seconds": wall, "timeout_seconds": timeout})
    }
    #[test]
    fn manifest_conflict_and_archived_paths_fail_closed() {
        let mut summary = Summary {
            manifest: Some([("source-sha".into(), Status::Sat)].into()),
            manifest_ids: [("gbd".into(), "source-sha".into())].into(),
            ..Summary::default()
        };
        let mut row = record("plain-sha", "a", Some("UNSAT"), "unsat_unchecked", 1.0, 10.0);
        row["instance"]["path"] = json!("/old/checkout/gbd.cnf.xz");
        summary.add(&row).unwrap();
        assert!(summary.has_issues());
        assert_eq!(summary.par2(&summary.groups[&("a".into(), "test".into())], Some(Status::Sat), None), Some(20.0));
        row["instance"]["path"] = json!("/old/checkout/unknown.cnf.xz");
        assert!(summary.add(&row).is_err());
        let dir = tempfile::tempdir().unwrap();
        let changed = dir.path().join("gbd.cnf.xz");
        std::fs::write(&changed, "different bytes").unwrap();
        row["instance"]["path"] = json!(changed);
        assert!(summary.add(&row).unwrap_err().to_string().contains("source digest differs"));
        assert_eq!(verdict(&json!({"verdict":"unsat_proof_missing"})).unwrap(), Verdict::Wrong);
    }

    #[test]
    fn manifest_denominator_does_not_depend_on_other_arms() {
        let mut summary = Summary {
            manifest: Some([("sat".into(), Status::Sat), ("unsat".into(), Status::Unsat)].into()),
            ..Summary::default()
        };
        summary.add(&record("sat", "a", None, "timeout", 10.0, 10.0)).unwrap();
        summary.add(&record("unsat", "a", Some("UNSAT"), "unsat_unchecked", 4.0, 10.0)).unwrap();
        let key = ("a".into(), "test".into());
        let before = summary.par2(&summary.groups[&key], Some(Status::Sat), None);
        assert_eq!(before, Some(20.0));
        summary.add(&record("sat", "b", Some("SAT"), "sat_verified", 1.0, 10.0)).unwrap();
        summary.add(&record("unsat", "b", None, "timeout", 10.0, 10.0)).unwrap();
        assert_eq!(summary.par2(&summary.groups[&key], Some(Status::Sat), None), before);
    }

    #[test]
    fn aggregates_and_penalizes_by_instance_status() {
        let mut summary = Summary {
            manifest: Some([("sat".into(), Status::Sat), ("unsat".into(), Status::Unsat)].into()),
            ..Summary::default()
        };
        for value in [
            record("sat", "a", Some("SAT"), "sat_verified", 2.0, 10.0),
            record("unsat", "a", Some("UNSAT"), "unsat_unchecked", 4.0, 10.0),
            record("sat", "b", None, "timeout", 10.0, 10.0),
            record("unsat", "b", Some("UNSAT"), "unsat_proof_verified", 6.0, 10.0),
        ] {
            summary.add(&value).unwrap();
        }
        let a = &summary.groups[&("a".into(), "test".into())];
        let b = &summary.groups[&("b".into(), "test".into())];
        assert_eq!(summary.par2(a, None, None), Some(3.0));
        assert_eq!(summary.par2(b, None, None), Some(13.0));
        assert_eq!(summary.par2(b, Some(Status::Sat), None), Some(20.0));
        assert_eq!(summary.par2(b, Some(Status::Unsat), None), Some(6.0));
        assert_eq!(summary.par2(b, None, Some(5.0)), Some(8.0));
        assert!(!summary.has_issues());
    }

    #[test]
    fn wrong_and_conflicting_claims_are_reported() {
        let mut summary = Summary::default();
        summary.add(&record("x", "a", Some("SAT"), "sat_verified", 1.0, 10.0)).unwrap();
        summary.add(&record("x", "b", Some("UNSAT"), "unsat_unchecked", 1.0, 10.0)).unwrap();
        assert!(summary.has_issues());
        let runs = &summary.groups[&("b".into(), "test".into())];
        assert_eq!(summary.par2(runs, Some(Status::Unsat), None), None);
        let mut wrong = Summary::default();
        wrong.add(&record("y", "a", Some("SAT"), "sat_invalid_model", 1.0, 10.0)).unwrap();
        assert!(wrong.has_issues());
        assert_eq!(wrong.par2(&wrong.groups[&("a".into(), "test".into())], None, None), Some(20.0));
    }

    #[test]
    fn par2_categories_use_manifest_not_wrong_claims() {
        let mut summary = Summary {
            manifest: Some(
                [
                    ("sat".into(), Status::Sat),
                    ("unsat_proof".into(), Status::Unsat),
                    ("unsat_unchecked".into(), Status::Unsat),
                    ("wrong_only".into(), Status::Sat),
                ]
                .into(),
            ),
            ..Summary::default()
        };
        for value in [
            record("sat", "reference", Some("SAT"), "sat_verified", 1.0, 10.0),
            record("sat", "wrong", Some("UNSAT"), "unsat_proof_failed", 1.0, 10.0),
            record("sat", "candidate", None, "timeout", 10.0, 10.0),
            record("unsat_proof", "reference", Some("UNSAT"), "unsat_proof_verified", 2.0, 10.0),
            record("unsat_proof", "wrong", Some("SAT"), "sat_invalid_model", 1.0, 10.0),
            record("unsat_proof", "candidate", None, "unknown", 10.0, 10.0),
            record("unsat_unchecked", "reference", Some("UNSAT"), "unsat_unchecked", 3.0, 10.0),
            record("unsat_unchecked", "wrong", Some("SAT"), "inconsistent", 1.0, 10.0),
            record("unsat_unchecked", "candidate", None, "crash", 1.0, 10.0),
            record("wrong_only", "wrong", Some("SAT"), "sat_invalid_model", 1.0, 10.0),
            record("wrong_only", "candidate", None, "timeout", 5.0, 5.0),
        ] {
            summary.add(&value).unwrap();
        }
        let candidate = &summary.groups[&("candidate".into(), "test".into())];
        assert_eq!(summary.par2(candidate, Some(Status::Sat), None), Some(15.0));
        assert_eq!(summary.par2(candidate, Some(Status::Unsat), None), Some(20.0));
        assert_eq!(summary.par2(candidate, None, None), Some(17.5));
        assert!(summary.has_issues());
        assert_eq!(summary.instances["sat"].claims.len(), 2);
        assert!(summary.instances["sat"].wrong);
        assert!(summary.instances["wrong_only"].trusted_statuses.is_empty());
    }

    #[test]
    fn classifies_all_verdicts() {
        for (name, expected) in [
            ("sat_verified", Verdict::Verified),
            ("unsat_proof_verified", Verdict::Verified),
            ("unsat_unchecked", Verdict::Unchecked),
            ("unsat_proof_inconclusive", Verdict::Unchecked),
            ("timeout", Verdict::TimeoutUnknown),
            ("unknown", Verdict::TimeoutUnknown),
            ("crash", Verdict::Crash),
            ("sat_invalid_model", Verdict::Wrong),
            ("unsat_proof_failed", Verdict::Wrong),
            ("inconsistent", Verdict::Wrong),
        ] {
            assert_eq!(verdict(&json!({"verdict": name})).unwrap(), expected);
        }
        assert!(verdict(&json!({"verdict": "unexpected"})).is_err());
    }
}
