use sat_ipasir::*;
use sat_testkit::oracle::brute_force_under;
use sat_types::{Cnf, Lit};
use std::ffi::{c_int, c_void};

unsafe extern "C" fn collect(state: *mut c_void, clause: *mut c_int) {
    // SAFETY: the caller supplies a live vector and a zero-terminated callback buffer.
    let output = unsafe { &mut *state.cast::<Vec<Vec<Lit>>>() };
    let mut result = Vec::new();
    let mut offset = 0;
    loop {
        // SAFETY: IPASIR guarantees the buffer is terminated and valid during this callback.
        let lit = unsafe { *clause.add(offset) };
        if lit == 0 {
            break;
        }
        result.push(Lit::from_dimacs(lit).unwrap());
        offset += 1;
    }
    output.push(result);
}

#[test]
fn exported_clauses_are_unconditional_consequences() {
    let mut random = 0x23456789abcdefu64;
    let mut sparse_exports = 0;
    let mut count = 0;
    for _ in 0..100 {
        let solver = ipasir_init();
        let mut exported: Vec<Vec<Lit>> = Vec::new();
        let mut cnf = Cnf::with_vars(9);
        // SAFETY: the solver and callback vector remain live and exclusively accessed.
        unsafe {
            ipasir_set_learn(solver, (&mut exported as *mut Vec<Vec<Lit>>).cast(), 9, Some(collect));
            for _ in 0..38 {
                let clause: Vec<i32> = (0..3)
                    .map(|_| {
                        random ^= random << 13;
                        random ^= random >> 7;
                        random ^= random << 17;
                        let v = (random % 9 + 1) as i32;
                        if random & 16 == 0 { v } else { -v }
                    })
                    .collect();
                cnf.add_dimacs_clause(&clause);
                for lit in clause {
                    let external = if lit.unsigned_abs() == 1 { lit.signum() * i32::MAX } else { lit };
                    ipasir_add(solver, external);
                }
                ipasir_add(solver, 0);
            }
            ipasir_assume(solver, i32::MAX);
            let _ = ipasir_solve(solver);
            ipasir_set_learn(solver, std::ptr::null_mut(), 0, None);
            ipasir_release(solver);
        }
        count += exported.len();
        for clause in exported {
            sparse_exports += usize::from(clause.iter().any(|lit| lit.var().to_dimacs() == i32::MAX));
            let negated: Vec<_> = clause
                .into_iter()
                .map(|lit| {
                    let external = lit.to_dimacs();
                    let dense = if external.unsigned_abs() == i32::MAX as u32 { external.signum() } else { external };
                    !Lit::from_dimacs(dense).unwrap()
                })
                .collect();
            assert!(brute_force_under(&cnf, &negated).is_none());
        }
    }
    assert!(count > 0);
    assert!(sparse_exports > 0);
}
