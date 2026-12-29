use super::*;
use crate::{Program, Solver};
use sat_types::Status;

fn assert_exhaustively_false(terms: &Terms, bad: Term, w: u32) {
    let program = Program::compile(terms, &[bad]).expect("predicate is in the word fragment");
    let mut regs = vec![0; program.instrs.len()];
    let mut inputs = vec![0; program.num_inputs()];
    assert!(inputs.len() <= 2);
    for value in 0..(1u64 << (w * inputs.len() as u32)) {
        for (i, input) in inputs.iter_mut().enumerate() {
            *input = (value >> (w * i as u32)) & ((1 << w) - 1);
        }
        assert!(!program.run(&inputs, &mut regs), "unsound implication, {w}-bit inputs {inputs:?}");
    }
}

/// Check every ordered pair of expressions, in both comparison polarities,
/// against all 16^2 and 256^2 assignments, not just one satisfying witness.
#[test]
fn every_proved_order_and_alias_excludes_all_small_counterexamples() {
    for w in [4, 8] {
        let mut t = Terms::new();
        let x = t.declare_bv("x", w);
        let y = t.declare_bv("y", w);
        let zero = t.bv_zero(w);
        let one = t.bv_u64(1, w);
        let max = t.bv_ones(w);
        let half = t.bv_u64((1 << (w - 1)) - 1, w);
        let sum = t.bvadd(x, y);
        let diff = t.bvsub(x, y);
        let decrement = t.bvsub(x, one);
        let twice_x = t.bvadd(x, x);
        let twice_y = t.bvadd(y, y);
        let next = t.bvadd(twice_x, one);
        let xx = t.zext(x, 1);
        let yy = t.zext(y, 1);
        let widened_sum = t.bvadd(xx, yy);
        let wrapped_sum = t.zext(sum, 1);
        let different = t.eq(x, y);
        let different = t.not(different);
        let positive = t.bvult(zero, x);
        let weak = t.bvule(x, y);
        let lt = t.bvult(x, y);
        let ge = t.bvuge(x, y);
        let small = t.bvule(y, half);
        let carry = t.bvult(sum, x);
        let no_carry = t.not(carry);
        let x_zero = t.eq(x, zero);
        let x_max = t.eq(x, max);
        let all =
            [x, y, zero, one, max, sum, diff, decrement, twice_x, twice_y, next, xx, yy, widened_sum, wrapped_sum];
        for assumptions in [
            vec![weak, different],
            vec![weak],
            vec![different],
            vec![positive],
            vec![x_zero],
            vec![x_max],
            vec![carry],
            vec![no_carry],
            vec![lt],
            vec![ge],
            vec![lt, small],
            vec![carry, positive, ge],
        ] {
            let meter = Meter { limit: Some(MAX_WORK), ..Meter::default() };
            let mut graph = Graph::new(&meter);
            for &a in &assumptions {
                let fact = Comparison::parse(&t, a).expect("supported comparison");
                graph.assume(&t, fact).expect("small graph");
            }
            for &word in &all {
                graph.demand_address(&t, word).expect("small word");
            }
            graph.propagate().expect("affordable propagation");
            let mut counterexamples = Vec::new();
            for &a in &all {
                for &b in &all {
                    if a == b || t.width(a) != t.width(b) {
                        continue;
                    }
                    let eq = t.eq(a, b);
                    if graph.prove_disequal(a, b) {
                        counterexamples.push(eq);
                    }
                    for atom in [eq, t.not(eq), t.bvult(a, b), t.bvule(a, b)] {
                        if let Some(value) = graph.prove_comparison(&t, atom) {
                            counterexamples.push(if value { t.not(atom) } else { atom });
                        }
                    }
                }
            }
            assert!(!meter.exhausted.get());
            let premise = t.and(&assumptions);
            let violation = t.or(&counterexamples);
            let bad = t.and2(premise, violation);
            assert_exhaustively_false(&t, bad, w);
            let derived = if assumptions == [weak, different] {
                Some(lt)
            } else if assumptions == [positive] {
                Some(t.bvult(decrement, x))
            } else if assumptions == [lt, small] {
                Some(t.bvult(next, twice_y))
            } else if assumptions == [carry] {
                Some(t.bvult(wrapped_sum, widened_sum))
            } else if assumptions == [no_carry] {
                Some(t.eq(wrapped_sum, widened_sum))
            } else {
                None
            };
            if let Some(goal) = derived {
                assert_eq!(graph.prove_comparison(&t, goal), Some(true), "{assumptions:?}");
            }
            if assumptions == [different] {
                assert_eq!(graph.prove_comparison(&t, lt), None, "no guessed order from !=");
            }
        }
    }
}

/// Pure eager CDCL checks the XOR of original and rewritten formulas. This
/// covers all four independent words (2^32 assignments at w=8) including
/// wrapping addresses, shared reads, opposite directions and satisfiable arms.
#[test]
fn disjunctive_pointer_rewrites_are_equivalent_in_the_eager_encoding() {
    for w in [4, 8] {
        for shared_base in [false, true] {
            let mut s = Solver::new();
            let [src, dst, i, j] = ["src", "dst", "i", "j"].map(|n| s.declare_bv(n, w));
            let dst = if shared_base { src } else { dst };
            let write = s.bvadd(dst, i);
            let read = s.bvadd(src, j);
            let order = s.bvule(dst, src);
            let before = s.bvult(i, j);
            let after = s.bvult(j, i);
            let no_write_wrap = s.bvuge(write, dst);
            let no_read_wrap = s.bvuge(read, src);
            let ram = s.declare_array("ram", w, w);
            let store = s.store(ram, write, j);
            let lhs = s.select(store, read);
            let rhs = s.select(ram, read);
            let same = s.eq(lhs, rhs);
            let bad = s.not(same);
            let impossible = s.and(&[order, before, no_write_wrap, no_read_wrap, bad]);
            let opposite = s.and2(after, bad);
            let possible_wrap = s.and(&[order, before, bad]);
            let same_index = s.eq(i, j);
            let possible_hit = s.and2(same_index, bad);
            for arms in [vec![impossible], vec![impossible, opposite, possible_wrap, possible_hit]] {
                let root = s.or(&arms);
                let mut stats = CheckTelemetry::default();
                let roots = simplify(&mut s, &[], &[root], MAX_WORK, None, &mut stats)
                    .expect("funded")
                    .expect("contextual rewrite");
                assert!(stats.bounds_alias_collapsed > 0);
                let rewritten = s.and(&roots);
                let violation = s.xor(root, rewritten);
                let cnf = s.certified_cnf_assuming(&[violation], 0).expect("eager word and array encoding");
                let mut cdcl = sat_cdcl::Solver::default();
                cdcl.add_cnf(cnf.cnf());
                assert_eq!(cdcl.solve(), Status::Unsat, "w={w}, shared={shared_base}, arms={arms:?}");
            }
        }
    }
}

#[test]
fn a_late_overlay_cap_rolls_back_the_earlier_rebuilt_or() {
    let mut terms = Terms::new();
    let [i, j, k] = ["i", "j", "k"].map(|n| terms.declare_bv(n, 8));
    let ij = terms.bvult(i, j);
    let jk = terms.bvult(j, k);
    let ki = terms.bvule(k, i);
    let impossible = terms.and(&[ij, jk, ki]);
    let p = terms.declare_bool("p");
    let q = terms.declare_bool("q");
    let first = terms.or(&[impossible, p, q]);
    let many: Vec<_> = (0..=MAX_OVERLAYS).map(|i| terms.declare_bool(&format!("choice{i}"))).collect();
    let second = terms.or(&many);
    let start = terms.len();
    let mut stats = CheckTelemetry::default();
    let capped = simplify(&mut terms, &[], &[first, second], MAX_WORK, None, &mut stats).expect("optional stop");
    assert_eq!(capped, None);
    assert_eq!((stats.bounds_cap_exits, stats.bounds_discharged), (1, 0));
    assert_eq!(terms.len(), start);
    let recycled = terms.declare_bool("fresh");
    assert_eq!(recycled.index(), start);
    let retry = simplify(&mut terms, &[], &[first], MAX_WORK, None, &mut stats).expect("funded");
    assert_eq!(retry, Some(vec![terms.or2(p, q)]));
}
