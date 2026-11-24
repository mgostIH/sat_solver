use sat_types::{Cnf, Model, Status, check_model};
use sat_types::dimacs::{ParseOptions, parse_dimacs, write_solution};
use std::env;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::time::Instant;

fn visit_edges(cnf: &Cnf, mut put: impl FnMut(usize, u32)) -> (usize, usize) {
    let (mut units, mut binaries) = (0, 0);
    for clause in cnf.clauses() {
        match *clause {
            [a] => {
                units += 1;
                put(a.code() ^ 1, a.code() as u32);
            }
            [a, b] => {
                binaries += 1;
                put(a.code() ^ 1, b.code() as u32);
                put(b.code() ^ 1, a.code() as u32);
            }
            _ => {}
        }
    }
    (units, binaries)
}

struct Graph {
    start: Vec<usize>,
    to: Vec<u32>,
}

impl Graph {
    fn build(cnf: &Cnf) -> (Self, usize, usize) {
        let mut start = vec![0; 2 * cnf.num_vars() as usize + 1];
        let (units, binaries) = visit_edges(cnf, |from, _| start[from + 1] += 1);
        for i in 1..start.len() {
            start[i] += start[i - 1];
        }
        let mut to = vec![0; units + 2 * binaries];
        let mut cursor = start[..start.len() - 1].to_vec();
        visit_edges(cnf, |from, target| {
            to[cursor[from]] = target;
            cursor[from] += 1;
        });
        (Self { start, to }, units, binaries)
    }

    fn outgoing(&self, v: usize) -> &[u32] {
        &self.to[self.start[v]..self.start[v + 1]]
    }
}

struct Workspace {
    rank: Vec<u32>,
    finish: Vec<u32>,
    // A frame holds a vertex and the index of its next edge. During SCC flood
    // fill the edge field is unused. Both DFS passes are iterative.
    stack: Vec<(u32, usize)>,
}

impl Workspace {
    fn new(n: usize) -> Self {
        Self { rank: vec![u32::MAX; n], finish: Vec::with_capacity(n), stack: Vec::new() }
    }

    fn candidate(&mut self, graph: &Graph, reverse_variables: bool) -> Option<Model> {
        let n = self.rank.len();
        self.rank.fill(u32::MAX);
        self.finish.clear();
        for i in 0..n {
            let var = if reverse_variables { n / 2 - 1 - i / 2 } else { i / 2 };
            let root = 2 * var + i % 2;
            if self.rank[root] != u32::MAX {
                continue;
            }
            self.rank[root] = 0;
            self.stack.push((root as u32, graph.start[root]));
            while let Some((v, next_edge)) = self.stack.last_mut() {
                if *next_edge == graph.start[*v as usize + 1] {
                    self.finish.push(*v);
                    self.stack.pop();
                    continue;
                }
                let target = graph.to[*next_edge];
                *next_edge += 1;
                if self.rank[target as usize] == u32::MAX {
                    self.rank[target as usize] = 0;
                    self.stack.push((target, graph.start[target as usize]));
                }
            }
        }

        self.rank.fill(u32::MAX);
        // Kosaraju: the transpose flood fills SCCs in source-to-sink order.
        // Contraposition makes predecessors of v the complements of the
        // outgoing neighbors of !v, so a separate transpose is not needed.
        let mut component = 0;
        for &root in self.finish.iter().rev() {
            if self.rank[root as usize] != u32::MAX {
                continue;
            }
            self.rank[root as usize] = component;
            self.stack.push((root, 0));
            while let Some((v, _)) = self.stack.pop() {
                for &target in graph.outgoing((v ^ 1) as usize) {
                    let prev = target ^ 1;
                    if self.rank[prev as usize] == u32::MAX {
                        self.rank[prev as usize] = component;
                        self.stack.push((prev, 0));
                    }
                }
            }
            component += 1;
        }

        if self.rank.chunks_exact(2).any(|rank| rank[0] == rank[1]) {
            return None;
        }
        // If a -> b and a were true and b false, ranks would satisfy
        // r(!a) < r(a) <= r(b) < r(!b) <= r(!a), a contradiction.
        Some(Model::from_values(self.rank.chunks_exact(2).map(|rank| rank[0] > rank[1])))
    }
}

fn sanity() {
    // Oracle works on literal integers and exhaustive bit assignments; it
    // does not use the implication graph or the main full-model checker.
    fn valid(clauses: impl Iterator<Item = impl AsRef<[i32]>>, mask: u32) -> bool {
        clauses.into_iter().all(|clause| {
            clause.as_ref().iter().any(|&lit| {
                ((mask >> (lit.unsigned_abs() - 1)) & 1 == 1) == (lit > 0)
            })
        })
    }

    let fixtures: &[(u32, &[&[i32]], bool, Option<[bool; 2]>)] = &[
        // Unit -> implication -> negative implication; mutual implication SCC.
        (4, &[&[1], &[-1, 2], &[-2, -3], &[3, -4], &[-3, 4], &[1, 3, 4]], true, Some([true, true])),
        // Forward and reverse pick different completions of 1 OR 2.
        (2, &[&[1, 2], &[-1, -2]], true, Some([true, true])),
        (2, &[&[1], &[-1, 2], &[-2]], false, None),
        // Unit/binary subformula is SAT, but the long clause rejects both.
        (3, &[&[-1], &[-2], &[-3], &[1, 2, 3]], true, Some([false, false])),
        (0, &[&[]], true, Some([false, false])),
    ];
    for (i, &(vars, clauses, expected_sat, expected_full)) in fixtures.iter().enumerate() {
        let skeleton = || clauses.iter().copied().filter(|clause| matches!(clause.len(), 1 | 2));
        let mut cnf = Cnf::with_vars(vars);
        for clause in clauses {
            cnf.add_dimacs_clause(clause);
        }
        let (graph, _, _) = Graph::build(&cnf);
        let mut workspace = Workspace::new(2 * vars as usize);
        let oracle_sat = (0..1 << vars).any(|mask| valid(skeleton(), mask));
        assert_eq!(oracle_sat, expected_sat, "fixture {i}");
        let mut masks = [None, None];
        for order in 0..2 {
            let model = workspace.candidate(&graph, order == 1);
            assert_eq!(model.is_some(), oracle_sat, "fixture {i} order {order}");
            if let Some(model) = model {
                let mask = model.dimacs_lits(vars).filter(|&lit| lit > 0)
                    .fold(0, |mask, lit| mask | 1 << (lit - 1));
                assert_eq!(model.dimacs_lits(vars).count(), vars as usize);
                assert!(valid(skeleton(), mask), "fixture {i} order {order}");
                let full = valid(clauses.iter().copied(), mask);
                assert_eq!(full, expected_full.unwrap()[order], "fixture {i} order {order}");
                assert_eq!(check_model(&cnf, &model).is_ok(), full);
                masks[order] = Some(mask);
            }
        }
        if i == 1 {
            assert_ne!(masks[0], masks[1], "fixture must exercise tie-order sensitivity");
        }
    }
    eprintln!("sanity: {} fixtures passed independent truth-table oracle (both orders)", fixtures.len());
}

struct Trial {
    assign_us: u128,
    check_us: u128,
    outcome: String,
}

fn trial(
    cnf: &Cnf,
    assign: impl FnOnce() -> Option<Model>,
    original: &Path,
    witness_dir: &Path,
    arm: &str,
) -> io::Result<Trial> {
    let start = Instant::now();
    let model = assign();
    let assign_us = start.elapsed().as_micros();
    let Some(model) = model else {
        return Ok(Trial { assign_us, check_us: 0, outcome: "no_candidate".into() });
    };
    let start = Instant::now();
    let checked = check_model(cnf, &model);
    let check_us = start.elapsed().as_micros();
    let outcome = match checked {
        Ok(()) => {
            let seed = original.parent().unwrap().file_name().unwrap().to_str().unwrap();
            let id = original.file_stem().unwrap().to_str().unwrap();
            let output = witness_dir.join(format!("{seed}-{id}-{arm}.sat"));
            let mut writer = BufWriter::new(File::create(output)?);
            write_solution(&mut writer, Status::Sat, Some(&model), cnf.num_vars())?;
            writer.flush()?;
            "verified".into()
        }
        Err(err) => {
            assert!(arm == "all_true" || arm == "all_false" || !matches!(err.clause.len(), 1 | 2),
                "invalid skeleton model: {} {arm}: {err}", original.display());
            format!("reject:{}:{}", err.index, err.clause.len())
        }
    };
    Ok(Trial { assign_us, check_us, outcome })
}

fn screen_one(path: &Path, witness_dir: &Path, out: &mut impl Write) -> Result<(), Box<dyn std::error::Error>> {
    let start = Instant::now();
    let bytes = fs::read(path)?;
    let read_us = start.elapsed().as_micros();
    let start = Instant::now();
    let parsed = parse_dimacs(&bytes, ParseOptions::default())?;
    let parse_us = start.elapsed().as_micros();
    let size = bytes.len();
    drop(bytes);
    assert!(parsed.warnings.is_empty());
    let cnf = parsed.cnf;

    let start = Instant::now();
    let (graph, units, binaries) = Graph::build(&cnf);
    let mut workspace = Workspace::new(2 * cnf.num_vars() as usize);
    let graph_us = start.elapsed().as_micros();
    let fwd = trial(&cnf, || workspace.candidate(&graph, false), path, witness_dir, "forward")?;
    let rev = if fwd.outcome == "no_candidate" {
        Trial { assign_us: 0, check_us: 0, outcome: "no_candidate".into() }
    } else {
        trial(&cnf, || workspace.candidate(&graph, true), path, witness_dir, "reverse")?
    };
    assert_eq!(fwd.outcome == "no_candidate", rev.outcome == "no_candidate");
    drop(workspace);
    drop(graph);
    let all_true = trial(&cnf, || Some(Model::from_values((0..cnf.num_vars()).map(|_| true))), path, witness_dir, "all_true")?;
    let all_false = trial(&cnf, || Some(Model::from_values((0..cnf.num_vars()).map(|_| false))), path, witness_dir, "all_false")?;

    write!(out, "{}\t{size}\t{}\t{}\t{units}\t{binaries}\t{read_us}\t{parse_us}\t{graph_us}",
        path.display(), cnf.num_vars(), cnf.num_clauses())?;
    for arm in [fwd, rev, all_true, all_false] {
        write!(out, "\t{}\t{}\t{}", arm.assign_us, arm.check_us, arm.outcome)?;
    }
    writeln!(out)?;
    out.flush()?;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    sanity();
    let mut args = env::args_os().skip(1);
    let witness_dir = args.next().expect("usage: driver WITNESS_DIR CNF...");
    let mut out = io::stdout().lock();
    write!(out, "path\tbytes\tvars\tclauses\tunits\tbinaries\tread_us\tparse_us\tgraph_us")?;
    for arm in ["forward", "reverse", "all_true", "all_false"] {
        write!(out, "\t{arm}_assign_us\t{arm}_check_us\t{arm}_outcome")?;
    }
    writeln!(out)?;
    for name in args {
        let path = Path::new(&name);
        if let Err(error) = screen_one(path, Path::new(&witness_dir), &mut out) {
            return Err(format!("{}: {error}", path.display()).into());
        }
    }
    Ok(())
}
