use sat_ipasir::*;
use sat_testkit::oracle::brute_force_under;
use sat_types::{Cnf, Lit};
use std::ffi::{c_int, c_void};
use std::io::Write;
use std::process::{Command, Stdio};

fn cadical_fresh(cnf: &Cnf, assumptions: &[Lit]) -> Option<i32> {
    let binary = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/bin/cadical");
    if !binary.exists() {
        return None;
    }
    let mut child = Command::new(binary).arg("-q").stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    writeln!(input, "p cnf {} {}", cnf.num_vars(), cnf.num_clauses() + assumptions.len()).unwrap();
    for clause in cnf.clauses() {
        for lit in clause {
            write!(input, "{} ", lit.to_dimacs()).unwrap();
        }
        writeln!(input, "0").unwrap();
    }
    for lit in assumptions {
        writeln!(input, "{} 0", lit.to_dimacs()).unwrap();
    }
    drop(input);
    child.wait().unwrap().code()
}

unsafe extern "C" fn stop(state: *mut c_void) -> c_int {
    // SAFETY: test supplies a valid pointer to an integer for this invocation.
    unsafe { *state.cast::<i32>() += 1 };
    1
}

#[test]
fn state_and_termination() {
    let solver = ipasir_init();
    // SAFETY: the handle is live and used exclusively throughout this test.
    unsafe {
        assert_eq!(ipasir_val(solver, 1), 0);
        assert_eq!(ipasir_failed(solver, 1), 0);
        ipasir_add(solver, 1);
        assert_eq!(ipasir_solve(solver), 0);
        ipasir_add(solver, 0);
        ipasir_assume(solver, -1);
        assert_eq!(ipasir_solve(solver), 20);
        assert_eq!(ipasir_failed(solver, -1), 1);
        assert_eq!(ipasir_solve(solver), 10);
        assert_eq!(ipasir_val(solver, 1), 1);
        assert_eq!(ipasir_val(solver, -1), 1);
        ipasir_add(solver, -1);
        ipasir_add(solver, 0);
        assert_eq!(ipasir_val(solver, 1), 0);
        assert_eq!(ipasir_solve(solver), 20);
        ipasir_release(solver);
        let other = ipasir_init();
        let mut count = 0;
        ipasir_set_terminate(other, (&mut count as *mut i32).cast(), Some(stop));
        assert_eq!(ipasir_solve(other), 0);
        assert!(count > 0);
        ipasir_set_terminate(other, std::ptr::null_mut(), None);
        assert_eq!(ipasir_solve(other), 10);
        ipasir_release(other);
        assert_eq!(ipasir_solve(std::ptr::null_mut()), 0);
    }
}

#[test]
fn incremental_random_matches_oracle() {
    let mut random = 0x123456789abcdefu64;
    let mut next = || {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        random
    };
    for session in 0..80 {
        let solver = ipasir_init();
        let mut cnf = Cnf::with_vars(6);
        // SAFETY: the handle is live and exclusively owned until release.
        unsafe {
            for step in 0..30 {
                if step % 3 == 0 {
                    let clause: Vec<i32> = (0..3)
                        .map(|_| {
                            let n = (next() % 6 + 1) as i32;
                            if next() & 1 == 0 { n } else { -n }
                        })
                        .collect();
                    cnf.add_dimacs_clause(&clause);
                    for lit in clause {
                        ipasir_add(solver, lit);
                    }
                    ipasir_add(solver, 0);
                }
                let assumptions: Vec<Lit> = (0..(next() % 4))
                    .map(|_| {
                        let n = (next() % 6 + 1) as i32;
                        Lit::from_dimacs(if next() & 1 == 0 { n } else { -n }).unwrap()
                    })
                    .collect();
                for lit in &assumptions {
                    ipasir_assume(solver, lit.to_dimacs());
                }
                let expected = if brute_force_under(&cnf, &assumptions).is_some() { 10 } else { 20 };
                if session < 4
                    && step < 10
                    && let Some(reference) = cadical_fresh(&cnf, &assumptions)
                {
                    assert_eq!(reference, expected);
                }
                assert_eq!(ipasir_solve(solver), expected);
            }
            ipasir_release(solver);
        }
    }
}
