//! A small canonical discharge independent of the incremental engine. Every
//! Boolean expression has one variable (its origin index + 1 in DIMACS), a
//! full defining equivalence and no simplification. Assertions and temporary
//! assumptions are *both* units. No optimized SMT inference is imported.

use super::budget::poll;
use super::{
    BooleanRefutation, OriginExprId, OriginOp, ProofError, ProofInterrupt, ProofLimit, ProofPhase, ProofQuery,
    QueryWork, Unsupported,
};
use crate::Kind;
use sat_types::{Cnf, Lit, Status, Var};
use std::io::{self, Write};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

pub(super) fn unsupported(query: &ProofQuery) -> Option<Unsupported> {
    if query.profile().require_original {
        return Some(Unsupported::MissingOriginBridge);
    }
    let boolean = query.expressions()[..query.constraint_nodes].iter().all(|expr| {
        expr.sort.is_bool()
            && matches!(
                expr.op,
                OriginOp::Variable(_)
                    | OriginOp::Builtin(
                        Kind::Bool(_) | Kind::Not | Kind::And | Kind::Or | Kind::Xor | Kind::Eq | Kind::Ite
                    )
            )
    });
    (!boolean).then_some(Unsupported::NonBoolean)
}

struct Encoding<'a> {
    cnf: Cnf,
    used: &'a mut usize,
    limit: usize,
}

impl Encoding<'_> {
    fn reserve_clause(&mut self, len: usize) -> Result<(), ProofError> {
        let remaining = (self.limit - *self.used)
            .checked_sub(size_of::<usize>())
            .ok_or(ProofError::BudgetExceeded(ProofLimit::EvidenceBytes))?;
        if len > remaining / size_of::<Lit>() {
            return Err(ProofError::BudgetExceeded(ProofLimit::EvidenceBytes));
        }
        *self.used += size_of::<usize>() + len * size_of::<Lit>();
        Ok(())
    }

    fn clause(&mut self, lits: &[Lit]) -> Result<(), ProofError> {
        self.reserve_clause(lits.len())?;
        self.cnf.add_clause(lits);
        Ok(())
    }

    fn define(&mut self, z: Lit, kind: Kind, args: &[OriginExprId]) -> Result<(), ProofError> {
        let arg = |i: usize| lit(args[i]);
        match kind {
            Kind::Bool(b) => self.clause(&[if b { z } else { !z }]),
            Kind::Not => {
                let a = arg(0);
                self.clause(&[!z, !a])?;
                self.clause(&[z, a])
            }
            Kind::And | Kind::Or => {
                // De Morgan: encode !z <=> AND(!args) for OR.
                let polarity = |l: Lit| if kind == Kind::And { l } else { !l };
                let z = polarity(z);
                self.reserve_clause(args.len() + 1)?;
                let mut reverse = Vec::with_capacity(args.len() + 1);
                reverse.push(z);
                for &id in args {
                    let a = polarity(lit(id));
                    self.clause(&[!z, a])?;
                    reverse.push(!a);
                }
                self.cnf.add_clause(&reverse);
                Ok(())
            }
            Kind::Xor | Kind::Eq => {
                let (a, b) = (arg(0), arg(1));
                let z = if kind == Kind::Eq { !z } else { z };
                self.clause(&[!z, a, b])?;
                self.clause(&[!z, !a, !b])?;
                self.clause(&[z, !a, b])?;
                self.clause(&[z, a, !b])
            }
            Kind::Ite => {
                let (c, a, b) = (arg(0), arg(1), arg(2));
                self.clause(&[!c, !a, z])?;
                self.clause(&[!c, a, !z])?;
                self.clause(&[c, !b, z])?;
                self.clause(&[c, b, !z])
            }
            _ => unreachable!("unsupported Boolean operator"),
        }
    }
}

fn lit(id: OriginExprId) -> Lit {
    Var::from_index(id.0).positive()
}

fn encode(query: &ProofQuery, stop: Option<&AtomicBool>, work: &mut QueryWork) -> Result<Cnf, ProofError> {
    if query.constraint_nodes > Var::MAX_INDEX as usize + 1 {
        return Err(ProofError::BudgetExceeded(ProofLimit::OriginNodes));
    }
    let mut enc = Encoding {
        cnf: Cnf::with_vars(query.constraint_nodes as u32),
        used: &mut work.evidence_bytes,
        limit: query.profile().max_evidence_bytes,
    };
    for (i, expr) in query.expressions()[..query.constraint_nodes].iter().enumerate() {
        poll(stop)?;
        if let OriginOp::Builtin(kind) = expr.op {
            enc.define(Var::from_index(i as u32).positive(), kind, &expr.args)?;
        }
    }
    for &root in query.assertions().iter().chain(query.assumptions()) {
        poll(stop)?;
        enc.clause(&[lit(root)])?;
    }
    Ok(enc.cnf)
}

// Unbuffered text ensures this limit applies before any DRAT data is
// retained. Do not hand a partial stream to the sink on any write error.
struct Output {
    bytes: Arc<Mutex<Vec<u8>>>,
    limit: usize,
}

impl Write for Output {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut bytes = self.bytes.lock().unwrap();
        if buf.len() > self.limit - bytes.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        bytes.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn load_and_solve(
    sat: &mut sat_cdcl::Solver,
    cnf: &Cnf,
    stop: Option<&AtomicBool>,
    interrupt: Option<ProofInterrupt>,
    limit: u64,
) -> Result<Status, ProofError> {
    // add_cnf does not poll either limit. Reserve the minimum insertion
    // charge from sat-cdcl's add_internal_clause before growing the variable
    // store. Propagation can spend more; check again between clauses.
    for clause in cnf.clauses() {
        poll(stop)?;
        if interrupt.as_ref().is_some_and(|f| f(ProofPhase::Loading)) {
            return Err(ProofError::Cancelled);
        }
        let remaining = limit.saturating_sub(sat.stats().work_ticks());
        if remaining < 2 * clause.len() as u64 + 1 {
            return Err(ProofError::BudgetExceeded(ProofLimit::ProofTicks));
        }
        if !sat.add_clause(clause) {
            break;
        }
    }
    poll(stop)?;
    if sat.stats().work_ticks() > limit {
        return Err(ProofError::BudgetExceeded(ProofLimit::ProofTicks));
    }
    if let Some(interrupt) = interrupt {
        sat.set_terminate_callback(Some(Arc::new(move || interrupt(ProofPhase::Solving))));
    }
    Ok(sat.solve())
}

pub(super) fn refute(
    query: ProofQuery,
    flag: Option<&Arc<AtomicBool>>,
    interrupt: Option<ProofInterrupt>,
    work: &mut QueryWork,
) -> Result<BooleanRefutation, ProofError> {
    let stop = flag.map(Arc::as_ref);
    let profile = query.profile();
    if profile.max_proof_ticks == 0 {
        return Err(ProofError::BudgetExceeded(ProofLimit::ProofTicks));
    }
    let cnf = encode(&query, stop, work)?;
    poll(stop)?;
    let limit = profile.max_evidence_bytes - work.evidence_bytes;
    // Even an immediate root conflict must emit the empty clause.
    if limit < b"0\n".len() {
        return Err(ProofError::BudgetExceeded(ProofLimit::EvidenceBytes));
    }
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let out = Output { bytes: bytes.clone(), limit };
    let mut sat = sat_cdcl::Solver::new(sat_cdcl::Config::baseline());
    if let Some(flag) = flag {
        sat.set_terminate_flag(flag.clone());
    }
    sat.set_tick_limit(Some(profile.max_proof_ticks));
    sat.set_proof(Box::new(out), sat_cdcl::ProofFormat::UnbufferedText);
    let status = load_and_solve(&mut sat, &cnf, stop, interrupt, profile.max_proof_ticks);
    let finish = sat.finish_proof();
    work.proof_cdcl_ticks = sat.stats().work_ticks();
    drop(sat);
    let drat = Arc::into_inner(bytes).unwrap().into_inner().unwrap();
    work.evidence_bytes += drat.len();
    poll(stop)?;
    if let Err(error) = finish {
        return Err(if error.kind() == io::ErrorKind::FileTooLarge {
            ProofError::BudgetExceeded(ProofLimit::EvidenceBytes)
        } else {
            error.into()
        });
    }
    let status = status?;
    if work.proof_cdcl_ticks > profile.max_proof_ticks
        || (status == Status::Unknown && work.proof_cdcl_ticks == profile.max_proof_ticks)
    {
        return Err(ProofError::BudgetExceeded(ProofLimit::ProofTicks));
    }
    // With no deadline or conflict limit, the only other Unknown here is
    // cooperative cancellation, including a one-shot callback already latched.
    if status == Status::Unknown {
        return Err(ProofError::Cancelled);
    }
    if status != Status::Unsat {
        return Err(ProofError::InconsistentVerdict);
    }
    Ok(BooleanRefutation { query, cnf, drat })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn even_an_empty_clause_needs_an_end_offset() {
        let mut used = 0;
        let mut enc = Encoding { cnf: Cnf::new(), used: &mut used, limit: size_of::<usize>() - 1 };
        assert!(matches!(enc.clause(&[]), Err(ProofError::BudgetExceeded(ProofLimit::EvidenceBytes))));
        assert_eq!(enc.cnf.num_clauses(), 0);
        assert_eq!(used, 0);
    }
}
