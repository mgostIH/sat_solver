use sat_ipasir::{ipasir_add, ipasir_assume, ipasir_init, ipasir_release, ipasir_solve};
use std::io::{self, BufRead};
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("usage: ipasir-replay FILE.icnf")?;
    let input = io::BufReader::new(std::fs::File::open(path)?);
    let solver = ipasir_init();
    let mut query = 0;
    for line in input.lines() {
        let line = line?;
        let line = line.trim();
        if line.is_empty() || line.starts_with('c') || line == "p inccnf" {
            continue;
        }
        let assumption = line.starts_with('a');
        let mut ended = false;
        for token in line.split_whitespace().skip(usize::from(assumption)) {
            let lit: i32 = token.parse()?;
            if lit == 0 {
                ended = true;
                break;
            }
            // SAFETY: `solver` remains live and exclusively owned until release.
            unsafe {
                if assumption {
                    ipasir_assume(solver, lit);
                } else {
                    ipasir_add(solver, lit);
                }
            }
        }
        if !ended {
            return Err("unterminated ICNF line".into());
        }
        // SAFETY: the handle is live and exclusively owned by this process.
        unsafe {
            if assumption {
                query += 1;
                let start = Instant::now();
                let status = ipasir_solve(solver);
                println!("{query} {status} {:.9}", start.elapsed().as_secs_f64());
            } else {
                ipasir_add(solver, 0);
            }
        }
    }
    // SAFETY: this is the unique, live handle returned by `ipasir_init`.
    unsafe { ipasir_release(solver) };
    Ok(())
}
