//! Throwaway (not committed): SMT-LIB2 file -> certified CNF as DIMACS.
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let text = std::fs::read_to_string(&args[1]).unwrap().replace("(check-sat)", "");
    let mut d = sat_smt::smtlib::Driver::new(sat_smt::Config::default());
    let mut sink = Vec::new();
    d.run(&text, &mut sink).unwrap();
    let cnf = d.solver_mut().certified_cnf(1 << 20).unwrap();
    let f = std::fs::File::create(&args[2]).unwrap();
    sat_types::dimacs::write_dimacs(std::io::BufWriter::new(f), cnf.cnf()).unwrap();
}
