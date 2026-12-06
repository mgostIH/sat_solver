//! A deliberately naive DRUP/DRAT checker, independent of any solver code.
//!
//! It replays a text DRAT proof: each added clause must yield a conflict by
//! unit propagation after asserting its negation against the current clause
//! set (RUP). [`check_drat`] also accepts a lemma that is RAT on its first
//! literal. Quadratic and slow by design; use drat-trim for anything but
//! tiny instances.

use sat_types::{Cnf, Lit};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrupStats {
    /// Accepted lemmas, RAT lemmas included.
    pub lemmas: usize,
    /// Lemmas accepted by the RAT check because they were not RUP.
    pub rat_lemmas: usize,
    pub deletions: usize,
}

fn normalize(mut clause: Vec<i32>) -> Vec<i32> {
    clause.sort_unstable();
    clause.dedup();
    clause
}

/// Checks that `proof` (text DRAT, RUP lemmas only) derives the empty clause from `cnf`.
pub fn check_drup(cnf: &Cnf, proof: &str) -> Result<DrupStats, String> {
    replay(cnf, proof, false, u64::MAX)
}

/// Like [`check_drup`], but a lemma that is not RUP may instead be RAT on its
/// first literal as written in the proof (the drat-trim convention): for every
/// clause `D` of the current set that contains the negated pivot, the resolvent
/// of the lemma with `D` must be RUP.
pub fn check_drat(cnf: &Cnf, proof: &str) -> Result<DrupStats, String> {
    replay(cnf, proof, true, u64::MAX)
}

/// Like [`check_drat`], but gives up with an error (neither accepting nor refuting
/// the proof) once it has visited `max_work` clause literals (input clauses indexed,
/// one unit per literal and clause, included), so that a caller can bound this
/// quadratic replay.
pub fn check_drat_bounded(cnf: &Cnf, proof: &str, max_work: u64) -> Result<DrupStats, String> {
    replay(cnf, proof, true, max_work)
}

/// The work bound of [`check_drat_bounded`] ran out.
struct Exhausted;

fn replay(cnf: &Cnf, proof: &str, allow_rat: bool, mut work: u64) -> Result<DrupStats, String> {
    let mut clauses: Vec<Option<Vec<i32>>> = Vec::new();
    let mut index: HashMap<Vec<i32>, Vec<usize>> = HashMap::new();
    fn add(clauses: &mut Vec<Option<Vec<i32>>>, index: &mut HashMap<Vec<i32>, Vec<usize>>, c: Vec<i32>) {
        index.entry(c.clone()).or_default().push(clauses.len());
        clauses.push(Some(c));
    }
    for clause in cnf.clauses() {
        // Indexing the input is charged before the copy, so the bound covers it too.
        work = work.checked_sub(clause.len() as u64 + 1).ok_or_else(|| {
            format!("work bound exhausted while indexing input clause {} (not checked)", clauses.len() + 1)
        })?;
        add(&mut clauses, &mut index, normalize(clause.iter().map(|l| l.to_dimacs()).collect()));
    }
    let mut stats = DrupStats { lemmas: 0, rat_lemmas: 0, deletions: 0 };
    let mut num_vars = cnf.num_vars() as usize;
    for (n, line) in proof.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('c') {
            continue;
        }
        let (delete, body) = match line.strip_prefix('d') {
            Some(rest) => (true, rest),
            None => (false, line),
        };
        // Every proof literal (addition or deletion) is charged before it is collected.
        let mut lits: Vec<i32> = Vec::new();
        for w in body.split_ascii_whitespace() {
            work = work.checked_sub(1).ok_or_else(|| {
                format!("proof line {}: work bound exhausted after {} lemmas (not checked)", n + 1, stats.lemmas)
            })?;
            lits.push(parse_literal(w).ok_or_else(|| format!("proof line {}: bad literal {w:?}", n + 1))?);
        }
        if lits.pop() != Some(0) || lits.contains(&0) {
            return Err(format!("proof line {}: not terminated by a single 0", n + 1));
        }
        let pivot = lits.first().copied();
        let lemma = normalize(lits);
        num_vars = num_vars.max(lemma.iter().map(|l| l.unsigned_abs() as usize).max().unwrap_or(0));
        if delete {
            let ids = index
                .get_mut(&lemma)
                .ok_or_else(|| format!("proof line {}: deleting absent clause {lemma:?}", n + 1))?;
            let id = ids.pop().ok_or_else(|| format!("proof line {}: deleting absent clause {lemma:?}", n + 1))?;
            clauses[id] = None;
            stats.deletions += 1;
            continue;
        }
        let exhausted =
            |_| format!("proof line {}: work bound exhausted after {} lemmas (not checked)", n + 1, stats.lemmas);
        if !is_rup(&clauses, &lemma, num_vars, &mut work).map_err(exhausted)? {
            if !allow_rat {
                return Err(format!("proof line {}: lemma {lemma:?} is not RUP", n + 1));
            }
            let rat = match pivot {
                Some(pivot) => is_rat(&clauses, &lemma, pivot, num_vars, &mut work).map_err(exhausted)?,
                None => false,
            };
            if !rat {
                return Err(format!(
                    "proof line {}: lemma {lemma:?} is neither RUP nor RAT on its first literal",
                    n + 1
                ));
            }
            stats.rat_lemmas += 1;
        }
        stats.lemmas += 1;
        if lemma.is_empty() {
            return Ok(stats);
        }
        add(&mut clauses, &mut index, lemma);
    }
    Err("proof does not derive the empty clause".into())
}

/// RAT on `pivot`: every resolvent of `lemma` with a current clause on `pivot` is RUP.
fn is_rat(
    clauses: &[Option<Vec<i32>>],
    lemma: &[i32],
    pivot: i32,
    num_vars: usize,
    work: &mut u64,
) -> Result<bool, Exhausted> {
    for slot in clauses {
        // Every visited slot costs work, a deleted one included.
        *work = work.checked_sub(slot.as_ref().map_or(0, Vec::len) as u64 + 1).ok_or(Exhausted)?;
        let Some(clause) = slot.as_ref().filter(|clause| clause.contains(&-pivot)) else { continue };
        let mut resolvent = lemma.to_vec();
        resolvent.extend(clause.iter().copied().filter(|&l| l != -pivot));
        if !is_rup(clauses, &normalize(resolvent), num_vars, work)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Parses a canonically spelled DIMACS integer (`0` or `-?[1-9][0-9]*`).
/// Rejecting `010`, `+1` and `-0` keeps this checker from reading a lemma
/// differently from drat-trim, which reads leading zeros as octal.
fn parse_literal(word: &str) -> Option<i32> {
    let digits = word.strip_prefix('-').unwrap_or(word);
    let canonical = word == "0"
        || (digits.starts_with(|c: char| ('1'..='9').contains(&c)) && digits.bytes().all(|b| b.is_ascii_digit()));
    if !canonical {
        return None;
    }
    word.parse().ok().filter(|&n: &i32| n != i32::MIN)
}

fn is_rup(clauses: &[Option<Vec<i32>>], lemma: &[i32], num_vars: usize, work: &mut u64) -> Result<bool, Exhausted> {
    // value[v]: 0 unassigned, 1 true, -1 false.
    *work = work.checked_sub(num_vars as u64 + 1).ok_or(Exhausted)?;
    let mut value = vec![0i8; num_vars + 1];
    let val = |value: &[i8], l: i32| -> i8 {
        let v = value[l.unsigned_abs() as usize];
        if l > 0 { v } else { -v }
    };
    for &l in lemma {
        if val(&value, l) > 0 {
            return Ok(true); // tautological lemma
        }
        value[l.unsigned_abs() as usize] = if l > 0 { -1 } else { 1 };
    }
    loop {
        let mut changed = false;
        for slot in clauses {
            *work = work.checked_sub(slot.as_ref().map_or(0, Vec::len) as u64 + 1).ok_or(Exhausted)?;
            let Some(clause) = slot else { continue };
            let mut unassigned = None;
            let mut free = 0;
            let mut satisfied = false;
            for &l in clause {
                match val(&value, l) {
                    1 => {
                        satisfied = true;
                        break;
                    }
                    0 => {
                        free += 1;
                        unassigned = Some(l);
                    }
                    _ => {}
                }
            }
            if satisfied {
                continue;
            }
            match free {
                0 => return Ok(true),
                1 => {
                    let l = unassigned.expect("one free literal");
                    value[l.unsigned_abs() as usize] = if l > 0 { 1 } else { -1 };
                    changed = true;
                }
                _ => {}
            }
        }
        if !changed {
            return Ok(false);
        }
    }
}

/// Literals as DIMACS integers, a convenience for tests.
pub fn dimacs(lits: &[Lit]) -> Vec<i32> {
    lits.iter().map(|l| l.to_dimacs()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_and_rejects_invalid_proofs() {
        let mut cnf = Cnf::new();
        for c in [[1, 2], [-1, 2], [1, -2], [-1, -2]] {
            cnf.add_dimacs_clause(&c);
        }
        assert!(check_drup(&cnf, "2 0\n0\n").is_ok());
        assert!(check_drup(&cnf, "0\n").is_err(), "empty clause is not RUP directly");
        assert!(check_drup(&cnf, "3 0\n").is_err(), "3 is not implied");
        assert!(check_drup(&cnf, "2 0\n").is_err(), "no empty clause");
        assert!(check_drup(&cnf, "d 1 2 0\nd 1 -2 0\n2 0\n0\n").is_err());
        assert!(check_drup(&cnf, "d 5 0\n").is_err());
        // Review finding: `010` must not be read as 10 (drat-trim reads octal 8).
        assert!(check_drup(&cnf, "02 0\n0\n").is_err());
        assert!(check_drup(&cnf, "+2 0\n0\n").is_err());
        assert!(check_drup(&cnf, "2 -0\n0\n").is_err());
    }

    /// A bounded check gives up (an error, not an acceptance) when its work runs out,
    /// and otherwise agrees with the unbounded one.
    #[test]
    fn bounded_check_gives_up_without_accepting() {
        let mut cnf = Cnf::new();
        for c in [[1, 2], [-1, 2], [1, -2], [-1, -2]] {
            cnf.add_dimacs_clause(&c);
        }
        let error = check_drat_bounded(&cnf, "2 0\n0\n", 3).expect_err("three literal visits cannot check a lemma");
        assert!(error.contains("work bound exhausted"), "{error}");
        assert_eq!(check_drat_bounded(&cnf, "2 0\n0\n", 1 << 20), check_drat(&cnf, "2 0\n0\n"));
        assert!(check_drat_bounded(&cnf, "3 0\n", 1 << 20).is_err(), "an invalid proof stays invalid");
        // Review regression: deleted clause slots are still scanned, so they cost work;
        // otherwise add/delete churn made the bounded replay quadratic for free.
        let churn = "5 0\nd 5 0\n".repeat(2_000) + "2 0\n0\n";
        assert!(check_drat(&cnf, &churn).is_ok(), "vacuous RAT units are valid");
        let error = check_drat_bounded(&cnf, &churn, 100_000).expect_err("tombstone scans exhaust the bound");
        assert!(error.contains("work bound exhausted"), "{error}");
        // Review regression: indexing the input is charged, so a huge CNF whose first
        // two clauses conflict cannot be indexed for free before the bound applies.
        let mut big = Cnf::new();
        big.add_dimacs_clause(&[1]);
        big.add_dimacs_clause(&[-1]);
        for _ in 0..10_000 {
            big.add_dimacs_clause(&[1]);
        }
        assert!(check_drat(&big, "0\n").is_ok());
        let error = check_drat_bounded(&big, "0\n", 8).expect_err("indexing 10,002 clauses costs work");
        assert!(error.contains("work bound exhausted"), "{error}");
        // Review regression: proof literals are charged too, so a deletion line of
        // 10,000 repeated literals cannot be parsed and normalized for free.
        let mut small = Cnf::new();
        for c in [[1], [-1], [2]] {
            small.add_dimacs_clause(&c);
        }
        let long = format!("d {}0\n0\n", "2 ".repeat(10_000));
        assert!(check_drat(&small, &long).is_ok());
        let error = check_drat_bounded(&small, &long, 16).expect_err("10,001 proof literals cost work");
        assert!(error.contains("work bound exhausted"), "{error}");
    }

    #[test]
    fn rat_is_checked_on_the_first_literal_only() {
        // (1 | 2) & (-1 | -2) is satisfiable, so no proof reaches the empty clause;
        // the error text tells whether every lemma was accepted.
        let mut cnf = Cnf::new();
        cnf.add_dimacs_clause(&[1, 2]);
        cnf.add_dimacs_clause(&[-1, -2]);
        let incomplete = "proof does not derive the empty clause";
        // Definition of a fresh variable 3 as "not 1": RAT on 3, then RAT on -3
        // because its resolvent with (3 | 1) is the input clause (1 | 2).
        assert_eq!(check_drat(&cnf, "3 1 0\n-3 2 0\n").unwrap_err(), incomplete);
        assert!(check_drup(&cnf, "3 1 0\n").unwrap_err().contains("is not RUP"));
        // Same clause, pivot 1: its resolvent with (-1 | -2) is not RUP.
        assert!(check_drat(&cnf, "1 3 0\n").unwrap_err().contains("neither RUP nor RAT"));
        // RAT on -3 fails when a resolvent is not implied.
        assert!(check_drat(&cnf, "3 1 0\n-3 -2 0\n").unwrap_err().contains("neither RUP nor RAT"));
        // A deleted clause no longer takes part in the RAT check.
        assert_eq!(check_drat(&cnf, "3 1 0\nd 1 3 0\n-3 -2 0\n").unwrap_err(), incomplete);
    }

    #[test]
    fn rat_definitions_count_separately_in_a_complete_proof() {
        // Bounded variable addition on the grid {1,2} x {3,4}; the refutation comes
        // from an unrelated part, so none of the four definition clauses is RUP.
        let mut cnf = Cnf::new();
        for c in [[1, 3], [1, 4], [2, 3], [2, 4], [6, 7], [6, -7], [-6, 7], [-6, -7]] {
            cnf.add_dimacs_clause(&c);
        }
        let proof = "5 1 0\n5 2 0\n-5 3 0\n-5 4 0\nd 1 3 0\nd 1 4 0\nd 2 3 0\nd 2 4 0\n6 0\n0\n";
        let stats = check_drat(&cnf, proof).unwrap();
        assert_eq!(stats.rat_lemmas, 4);
        assert_eq!(stats.lemmas, 6);
        assert!(check_drup(&cnf, proof).is_err());
    }
}
