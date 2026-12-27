//! Wave S2.2 integration tests: demand-sliced variable shifts and ByteSelect cones.

use sat_smt::{BvVal, Config, SolveResult, Solver, Term, UnsatCert};

fn blast_solver(slice_shifts: bool) -> Solver {
    Solver::with_config(Config { exhaustive_limit: 0, prop_steps: 0, slice_shifts, ..Config::default() })
}

fn byte_select_shift(s: &mut Solver, src: Term, idx: Term) -> Term {
    let sw = s.width(src);
    let bits = sw.clamp(16, 2048);
    let selected = if sw > bits { s.extract(src, bits - 1, 0) } else { s.zext(src, bits - sw) };
    let idx_w = s.width(idx);
    let idx_wide = if idx_w < bits { s.zext(idx, bits - idx_w) } else { s.extract(idx, bits - 1, 0) };
    let three = s.bv_u64(3, bits);
    let shift = s.bvshl(idx_wide, three);
    s.bvlshr(selected, shift)
}

fn check_concrete_slice(width: u32, src_val: &BvVal, sh_width: u32, sh_val: &BvVal, lo: u32, hi: u32, op: u8) {
    let expected = match op {
        0 => src_val.lshr(&sh_val.resize(width)).extract(hi, lo),
        1 => src_val.shl(&sh_val.resize(width)).extract(hi, lo),
        _ => src_val.ashr(&sh_val.resize(width)).extract(hi, lo),
    };
    for slice_shifts in [true, false] {
        let mut s = blast_solver(slice_shifts);
        let src = s.declare_bv("src", width);
        let sh = s.declare_bv("sh", sh_width);
        let sh_fit = if sh_width < width {
            s.zext(sh, width - sh_width)
        } else if sh_width > width {
            s.extract(sh, width - 1, 0)
        } else {
            sh
        };
        let shifted = match op {
            0 => s.bvlshr(src, sh_fit),
            1 => s.bvshl(src, sh_fit),
            _ => s.bvashr(src, sh_fit),
        };
        let slice = s.extract(shifted, hi, lo);
        let exp = s.bv(expected.clone());
        let src_c = s.bv(src_val.clone());
        let sh_c = s.bv(sh_val.clone());
        let src_ok = s.eq(src, src_c);
        let sh_ok = s.eq(sh, sh_c);
        let same = s.eq(slice, exp);
        let bad = s.not(same);
        s.assert(src_ok);
        s.assert(sh_ok);
        s.assert(bad);
        let res = s.check_sat();
        assert!(
            matches!(res, SolveResult::Unsat(UnsatCert::SmtUnsat)),
            "op={op} w={width} [{hi}:{lo}] sh={sh_val} sliced={slice_shifts}: got {res:?}"
        );
    }
}

#[test]
fn byte_select_all_bytes_for_small_and_medium_widths() {
    let widths = [16u32, 24, 48, 64, 72, 100, 127, 128];
    for &w in &widths {
        let byte_count = w.div_ceil(8);
        let mut pattern = vec![0u8; byte_count as usize];
        for (i, b) in pattern.iter_mut().enumerate() {
            *b = ((i as u8).wrapping_mul(37)).wrapping_add(0x5a);
        }
        let src_val = BvVal::from_le_bytes(&pattern, w);
        for idx in (0..byte_count + 2).chain([255]) {
            for is_sliced in [true, false] {
                let mut s = blast_solver(is_sliced);
                let src = s.declare_bv("src", w);
                let id = s.declare_bv("idx", 8);
                let shifted = byte_select_shift(&mut s, src, id);
                let byte = s.extract(shifted, 7, 0);
                let bits = s.width(shifted);
                let shift_bv = BvVal::from_u64(u64::from(idx), bits).shl_const(3);
                let expected = src_val.zero_extend(bits - w).lshr(&shift_bv).extract(7, 0);
                let idx_c = s.bv_u64(u64::from(idx), 8);
                let src_c = s.bv(src_val.clone());
                let exp_c = s.bv(expected);
                let idx_ok = s.eq(id, idx_c);
                let src_ok = s.eq(src, src_c);
                let same = s.eq(byte, exp_c);
                let bad = s.not(same);
                s.assert(src_ok);
                s.assert(idx_ok);
                s.assert(bad);
                let res = s.check_sat();
                assert!(
                    matches!(res, SolveResult::Unsat(UnsatCert::SmtUnsat)),
                    "w={w} idx={idx} sliced={is_sliced}: {res:?}"
                );
            }
        }
        let mut s = blast_solver(true);
        let src = s.declare_bv("src", w);
        let idx = s.declare_bv("idx", 8);
        let shifted = byte_select_shift(&mut s, src, idx);
        let sliced_byte = s.extract(shifted, 7, 0);
        let mut ref_byte = s.bv_zero(8);
        for bi in (0..byte_count).rev() {
            let lo = 8 * bi;
            let hi = (lo + 7).min(w - 1);
            let piece = s.extract(src, hi, lo);
            let padded = if hi - lo + 1 < 8 { s.zext(piece, 7 - (hi - lo)) } else { piece };
            let bi_c = s.bv_u64(u64::from(bi), 8);
            let cond = s.eq(idx, bi_c);
            ref_byte = s.ite(cond, padded, ref_byte);
        }
        let same = s.eq(sliced_byte, ref_byte);
        let bad = s.not(same);
        s.assert(bad);
        let res = s.check_sat();
        assert!(matches!(res, SolveResult::Unsat(UnsatCert::SmtUnsat)), "symbolic ByteSelect miter w={w}: {res:?}");
        assert!(s.stats().sliced_shifts >= 1, "expected demand-sliced shift to fire on w={w}");
    }
}

#[test]
fn large_widths_boundaries_oversized_shifts_and_extensions() {
    let widths = [255u32, 256, 512, 1000, 2048];
    for &w in &widths {
        let last_byte = (w - 1) / 8;
        let mut limbs = vec![0u64; (w as usize).div_ceil(64)];
        for (i, limb) in limbs.iter_mut().enumerate() {
            *limb = 0x9e37_79b9_7f4a_7c15_u64.wrapping_mul(i as u64 + 1) ^ 0xa5a5_5a5a_f0f0_0f0f;
        }
        let src_val = BvVal::from_limbs(w, &limbs);
        let indices = [0u32, 1, last_byte.saturating_sub(1), last_byte, last_byte + 1, 255];
        for &idx in &indices {
            let sh_val = BvVal::from_u64(u64::from(idx) * 8, w);
            check_concrete_slice(w, &src_val, w, &sh_val, 0, 7, 0);
        }
        let max_sh = BvVal::ones(w);
        let shifts = [
            BvVal::zero(w),
            BvVal::from_u64(1, w),
            BvVal::from_u64(u64::from(w - 1), w),
            BvVal::from_u64(u64::from(w), w),
            BvVal::from_u64(u64::from(w + 1), w),
            max_sh,
        ];
        for sh_val in &shifts {
            for op in [0u8, 1, 2] {
                check_concrete_slice(w, &src_val, w, sh_val, 0, 7, op);
                check_concrete_slice(w, &src_val, w, sh_val, w - 8, w - 1, op);
            }
        }
    }

    for &signed in &[false, true] {
        let mut s_sliced = blast_solver(true);
        let mut s_full = blast_solver(false);
        let run = |s: &mut Solver| {
            let x = s.declare_bv("x", 100);
            let sh_narrow = s.declare_bv("sh", 10);
            let wide = if signed { s.sext(x, 155) } else { s.zext(x, 155) };
            let sh = s.zext(sh_narrow, 245);
            let shifted = s.bvlshr(wide, sh);
            let slice = s.extract(shifted, 15, 4);
            let target = s.bv_u64(0x025, 12);
            let hit = s.eq(slice, target);
            s.assert(hit);
            let c255 = s.bv_u64(255, 10);
            let ge = s.bvuge(sh_narrow, c255);
            s.push();
            s.assert(ge);
            let r = s.check_sat();
            s.pop(1);
            assert!(matches!(r, SolveResult::Unsat(UnsatCert::SmtUnsat)), "signed={signed} target!=0 at sh>=255");
            // At sh = 90, slice [15:4] reads wide[105:94]: low 6 bits are x[99:94] (0x25 -> MSB x[99]=1),
            // upper 6 bits are 0 for zext (matches 0x025 => Sat) and 1 for sext (0xfe5 != 0x025 => Unsat).
            let c90 = s.bv_u64(90, 10);
            let at_90 = s.eq(sh_narrow, c90);
            s.assert(at_90);
            s.check_sat()
        };
        let r1 = run(&mut s_sliced);
        let r2 = run(&mut s_full);
        assert_eq!(r1.status(), r2.status(), "signed={signed} sliced vs full");
        if signed {
            assert!(matches!(r1, SolveResult::Unsat(UnsatCert::SmtUnsat)), "sext must fail 0x025 when MSB=1");
        } else {
            assert!(matches!(r1, SolveResult::Sat(_)), "zext must match 0x025 at sh=90");
        }
        assert!(s_sliced.stats().sliced_shifts >= 1);
    }

    // Wide shift operand where upper bits (above 2^stages) are nonzero must zero lshr.
    let mut s = blast_solver(true);
    let src = s.declare_bv("src", 1000);
    let sh = s.declare_bv("sh", 1000);
    let shifted = s.bvlshr(src, sh);
    let byte = s.extract(shifted, 7, 0);
    let one = s.bv_u64(1, 1000);
    let c500 = s.bv_u64(500, 1000);
    let high_bit = s.bvshl(one, c500);
    let sh_ge = s.bvuge(sh, high_bit);
    let zero8 = s.bv_zero(8);
    let is_zero = s.eq(byte, zero8);
    let nonzero = s.not(is_zero);
    s.assert(sh_ge);
    s.assert(nonzero);
    let res = s.check_sat();
    assert!(matches!(res, SolveResult::Unsat(UnsatCert::SmtUnsat)), "wide shift upper bits must zero lshr");
    assert!(s.stats().sliced_shifts >= 1);
}

#[test]
fn wide_shift_sharing_with_overlapping_slices_and_full_word_consumer() {
    let mut s = blast_solver(true);
    let src = s.declare_bv("src", 256);
    let sh = s.declare_bv("sh", 9);
    let sh_wide = s.zext(sh, 247);
    let shifted = s.bvlshr(src, sh_wide);

    let b0 = s.extract(shifted, 7, 0);
    let b1 = s.extract(shifted, 15, 8);
    let overlap = s.extract(shifted, 11, 4);
    let cd = s.bv_u64(0xcd, 8);
    let ab = s.bv_u64(0xab, 8);
    let b0_ok = s.eq(b0, cd);
    let b1_ok = s.eq(b1, ab);
    s.assert(b0_ok);
    s.assert(b1_ok);
    let r1 = s.check_sat();
    assert!(matches!(r1, SolveResult::Sat(_)));
    assert!(s.stats().sliced_shifts >= 2, "expected narrow slices to be demand-sliced");

    let expected_overlap = s.bv_u64(0xbc, 8);
    s.push();
    let same_ov = s.eq(overlap, expected_overlap);
    let bad_ov = s.not(same_ov);
    s.assert(bad_ov);
    let r_ov = s.check_sat();
    assert!(matches!(r_ov, SolveResult::Unsat(UnsatCert::SmtUnsat)));
    s.pop(1);

    let full_low16 = s.extract(shifted, 15, 0);
    let full_expected = s.declare_bv("full_exp", 256);
    let abcd = s.bv_u64(0xabcd, 16);
    s.push();
    let eq_full = s.eq(shifted, full_expected);
    s.assert(eq_full);
    let exp_low16 = s.extract(full_expected, 15, 0);
    let same_16 = s.eq(exp_low16, abcd);
    let bad_16 = s.not(same_16);
    s.assert(bad_16);
    let r_full = s.check_sat();
    assert!(matches!(r_full, SolveResult::Unsat(UnsatCert::SmtUnsat)), "full word must agree with earlier slices");
    s.pop(1);

    let eq_full = s.eq(shifted, full_expected);
    let eq_low = s.eq(full_low16, abcd);
    let c240 = s.bv_u64(240, 9);
    let eq_sh = s.eq(sh, c240);
    s.assert(eq_full);
    s.assert(eq_low);
    s.assert(eq_sh);
    let r_both = s.check_sat();
    assert!(matches!(r_both, SolveResult::Sat(_)));
    if let SolveResult::Sat(model) = r_both {
        let src_v = model.eval_bv(s.terms(), src).unwrap();
        let sh_v = model.eval_bv(s.terms(), sh_wide).unwrap();
        let full_v = model.eval_bv(s.terms(), full_expected).unwrap();
        assert_eq!(full_v, src_v.lshr(&sh_v));
        assert_eq!(full_v.extract(15, 0).to_u64(), Some(0xabcd));
    }
}

#[test]
fn gate_count_table_demand_sliced_vs_full_blast() {
    let cases = [
        ("byte_sel_256_b0", 256u32, 0u32, 7u32, true),
        ("byte_sel_512_b0", 512, 0, 7, true),
        ("byte_sel_1000_b0", 1000, 0, 7, true),
        ("byte_sel_2048_b0", 2048, 0, 7, true),
        ("sym_lshr_256_b0", 256, 0, 7, false),
        ("sym_lshr_1000_b0", 1000, 0, 7, false),
        ("sym_lshr_2048_b0", 2048, 0, 7, false),
        ("sym_lshr_2048_top", 2048, 2040, 2047, false),
    ];

    eprintln!(
        "\nS2.2 table: {:<20} | {:>8} {:>8} {:>7} | {:>7} {:>7}",
        "case", "sliced_g", "full_g", "ratio", "s_ticks", "f_ticks"
    );
    for (label, width, lo, hi, byte_sel) in cases {
        let run = |slice_shifts: bool| {
            let mut s = blast_solver(slice_shifts);
            let src = s.declare_bv("src", width);
            let shifted = if byte_sel {
                let idx = s.declare_bv("idx", 8);
                byte_select_shift(&mut s, src, idx)
            } else {
                let sh = s.declare_bv("sh", width);
                s.bvlshr(src, sh)
            };
            let slice = s.extract(shifted, hi, lo);
            let target = s.bv_u64(0xa5, hi - lo + 1);
            let c1 = s.eq(slice, target);
            s.assert(c1);
            let res = s.check_sat();
            assert!(matches!(res, SolveResult::Sat(_)), "{label} sliced={slice_shifts}: {res:?}");
            let t = s.last_check_telemetry().clone();
            (t.fresh_gates, t.cdcl_ticks, s.stats().sliced_shifts)
        };

        let (sg, st, count) = run(true);
        let (fg, ft, fcount) = run(false);
        assert!(count >= 1, "{label}: expected sliced_shifts >= 1");
        assert_eq!(fcount, 0);
        assert!(sg < fg, "{label}: expected sliced gates {sg} < full gates {fg}");
        let ratio = fg as f64 / sg.max(1) as f64;
        eprintln!("S2.2 table: {:<20} | {:>8} {:>8} {:>6.2}x | {:>7} {:>7}", label, sg, fg, ratio, st, ft);
    }
}

#[test]
fn symbolic_shl_ashr_one_bit_full_width_and_certified_cnf() {
    // Symbolic BvAshr with explicit msb = 1 and msb = 0, plus wide-shift overflow.
    for &msb_one in &[false, true] {
        let mut s = blast_solver(true);
        let src = s.declare_bv("src", 128);
        let sh = s.declare_bv("sh", 128);
        let msb_bit = s.extract(src, 127, 127);
        let msb_target = s.bv_u64(u64::from(msb_one), 1);
        let msb_ok = s.eq(msb_bit, msb_target);
        s.assert(msb_ok);
        let shifted = s.bvashr(src, sh);
        let slice = s.extract(shifted, 7, 0);
        let c128 = s.bv_u64(128, 128);
        let overflow = s.bvuge(sh, c128);
        let expected_fill = if msb_one { s.bv_u64(0xff, 8) } else { s.bv_zero(8) };
        let same_fill = s.eq(slice, expected_fill);
        let bad_fill = s.not(same_fill);
        s.push();
        s.assert(overflow);
        s.assert(bad_fill);
        let res = s.check_sat();
        assert!(matches!(res, SolveResult::Unsat(UnsatCert::SmtUnsat)), "ashr overflow msb={msb_one}: {res:?}");
        assert!(s.stats().sliced_shifts >= 1);
        s.pop(1);

        // Non-overflow symbolic miter: sh = zext(k_3) so sh ranges symbolically over 0..=7.
        let mut s2 = blast_solver(true);
        let src2 = s2.declare_bv("src2", 128);
        let k = s2.declare_bv("k", 3);
        let sh2 = s2.zext(k, 125);
        let msb_bit2 = s2.extract(src2, 127, 127);
        let msb_t2 = s2.bv_u64(u64::from(msb_one), 1);
        let msb_ok2 = s2.eq(msb_bit2, msb_t2);
        s2.assert(msb_ok2);
        let shifted2 = s2.bvashr(src2, sh2);
        let slice2 = s2.extract(shifted2, 7, 0);
        let mut ref_byte = s2.extract(src2, 7, 0);
        for amt in 1..=7u32 {
            let amt_c = s2.bv_u64(u64::from(amt), 3);
            let hit = s2.eq(k, amt_c);
            let piece = s2.extract(src2, 7 + amt, amt);
            ref_byte = s2.ite(hit, piece, ref_byte);
        }
        let same_ref = s2.eq(slice2, ref_byte);
        let bad_ref = s2.not(same_ref);
        s2.assert(bad_ref);
        let res_miter = s2.check_sat();
        assert!(
            matches!(res_miter, SolveResult::Unsat(UnsatCert::SmtUnsat)),
            "ashr miter msb={msb_one}: {res_miter:?}"
        );
        assert!(s2.stats().sliced_shifts >= 1, "ashr in-range miter must invoke shift_slice");
    }

    // Symbolic BvShl narrow demand at LSB vs MSB, plus wide-shift overflow zeroing.
    let mut s = blast_solver(true);
    let src = s.declare_bv("src", 128);
    let sh = s.declare_bv("sh", 128);
    let shifted = s.bvshl(src, sh);
    let lsb = s.extract(shifted, 7, 0);
    let msb = s.extract(shifted, 127, 120);
    let c128 = s.bv_u64(128, 128);
    let overflow = s.bvuge(sh, c128);
    let zero8 = s.bv_zero(8);
    let lsb_z = s.eq(lsb, zero8);
    let lsb_ne = s.not(lsb_z);
    let msb_z = s.eq(msb, zero8);
    let msb_ne = s.not(msb_z);
    let any_ne = s.or2(lsb_ne, msb_ne);
    s.push();
    s.assert(overflow);
    s.assert(any_ne);
    assert!(matches!(s.check_sat(), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    assert!(s.stats().sliced_shifts >= 2);
    s.pop(1);

    // Non-overflow symbolic BvShl miter: sh = 120 + zext(k_3) ranges symbolically over 120..=127.
    let mut s_shl = blast_solver(true);
    let src_s = s_shl.declare_bv("src_s", 128);
    let k_s = s_shl.declare_bv("k_s", 3);
    let k_wide = s_shl.zext(k_s, 125);
    let c120 = s_shl.bv_u64(120, 128);
    let sh_s = s_shl.bvadd(c120, k_wide);
    let shifted_s = s_shl.bvshl(src_s, sh_s);
    let msb_s = s_shl.extract(shifted_s, 127, 120);
    let mut ref_msb = s_shl.extract(src_s, 7, 0);
    for amt in 1..=7u32 {
        let amt_c = s_shl.bv_u64(u64::from(amt), 3);
        let hit = s_shl.eq(k_s, amt_c);
        let low = s_shl.extract(src_s, 7 - amt, 0);
        let zeros = s_shl.bv_zero(amt);
        let shifted_ref = s_shl.concat(low, zeros);
        ref_msb = s_shl.ite(hit, shifted_ref, ref_msb);
    }
    let same_msb = s_shl.eq(msb_s, ref_msb);
    let bad_msb = s_shl.not(same_msb);
    s_shl.assert(bad_msb);
    assert!(matches!(s_shl.check_sat(), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    assert!(s_shl.stats().sliced_shifts >= 1, "shl in-range miter must invoke shift_slice");

    // 1-bit demand (lo == hi) uses shift_slice.
    let mut s = blast_solver(true);
    let src = s.declare_bv("src", 256);
    let sh = s.declare_bv("sh", 256);
    let shifted = s.bvlshr(src, sh);
    let bit = s.extract(shifted, 17, 17);
    let one1 = s.bv_u64(1, 1);
    let eq_bit = s.eq(bit, one1);
    s.assert(eq_bit);
    let res = s.check_sat();
    assert!(matches!(res, SolveResult::Sat(_)));
    assert!(s.stats().sliced_shifts >= 1);

    // width == 1 / full-width extract does NOT invoke shift_slice.
    let mut s = blast_solver(true);
    let src1 = s.declare_bv("src1", 1);
    let sh1 = s.declare_bv("sh1", 1);
    let shifted1 = s.bvlshr(src1, sh1);
    let one1 = s.bv_u64(1, 1);
    let eq1 = s.eq(shifted1, one1);
    s.assert(eq1);
    assert!(matches!(s.check_sat(), SolveResult::Sat(_)));
    assert_eq!(s.stats().sliced_shifts, 0);

    // All-fill slice: (x << concat(h, 1))[0:0] emits 0 overflow gates even under certified_cnf(gate_limit = 0).
    let mut s = Solver::with_config(Config {
        exhaustive_limit: 0,
        prop_steps: 0,
        gate_limit: 0,
        slice_shifts: true,
        ..Config::default()
    });
    let x = s.declare_bv("x", 256);
    let h = s.declare_bv("h", 255);
    let one1 = s.bv_u64(1, 1);
    let sh_odd = s.concat(h, one1);
    let shl = s.bvshl(x, sh_odd);
    let bit0 = s.extract(shl, 0, 0);
    let zero1 = s.bv_zero(1);
    let is_zero = s.eq(bit0, zero1);
    let bad = s.not(is_zero);
    s.assert(bad);
    let cert = s.certified_cnf(16).expect("all-fill slice must emit 0 gates");
    let mut cdcl = sat_cdcl::Solver::new(sat_cdcl::Config::default());
    cdcl.ensure_vars(cert.cnf().num_vars());
    for cl in cert.cnf().clauses() {
        cdcl.add_clause(cl);
    }
    assert_eq!(cdcl.solve(), sat_types::Status::Unsat);

    // All-fill ashr sign bit: (ashr(x, concat(h, 0)))[15:15] == x[15:15] emits 0 gates.
    let mut s = Solver::with_config(Config {
        exhaustive_limit: 0,
        prop_steps: 0,
        gate_limit: 0,
        slice_shifts: true,
        ..Config::default()
    });
    let x = s.declare_bv("x", 16);
    let h = s.declare_bv("h", 15);
    let zero1 = s.bv_zero(1);
    let sh_even = s.concat(h, zero1);
    let ashr = s.bvashr(x, sh_even);
    let top = s.extract(ashr, 15, 15);
    let x_msb = s.extract(x, 15, 15);
    let same_msb = s.eq(top, x_msb);
    let bad_msb = s.not(same_msb);
    s.assert(bad_msb);
    let cert = s.certified_cnf(16).expect("all-fill ashr sign bit must emit 0 gates");
    let mut cdcl = sat_cdcl::Solver::new(sat_cdcl::Config::default());
    cdcl.ensure_vars(cert.cnf().num_vars());
    for cl in cert.cnf().clauses() {
        cdcl.add_clause(cl);
    }
    assert_eq!(cdcl.solve(), sat_types::Status::Unsat);

    // Gate limit mid-shift_slice cleanly returns Reason::GateLimit.
    let mut s = Solver::with_config(Config {
        exhaustive_limit: 0,
        prop_steps: 0,
        gate_limit: 16,
        slice_shifts: true,
        ..Config::default()
    });
    let x = s.declare_bv("x", 256);
    let sh = s.declare_bv("sh", 256);
    let shifted = s.bvlshr(x, sh);
    let b0 = s.extract(shifted, 7, 0);
    let target = s.bv_u64(0x55, 8);
    let eq_t = s.eq(b0, target);
    s.assert(eq_t);
    assert!(matches!(s.check_sat(), SolveResult::Unknown(sat_smt::Reason::GateLimit)));

    // certified_cnf() with slice_shifts = true produces a sound SAT encoding.
    let mut s = blast_solver(true);
    let x = s.declare_bv("x", 128);
    let sh = s.declare_bv("sh", 128);
    let shifted = s.bvlshr(x, sh);
    let b0 = s.extract(shifted, 7, 0);
    let target = s.bv_u64(0x3c, 8);
    let eq_t = s.eq(b0, target);
    let c4 = s.bv_u64(4, 128);
    let eq_sh = s.eq(sh, c4);
    s.assert(eq_t);
    s.assert(eq_sh);
    let cert = s.certified_cnf(16).expect("certified cnf succeeds");
    let mut cdcl = sat_cdcl::Solver::new(sat_cdcl::Config::default());
    cdcl.ensure_vars(cert.cnf().num_vars());
    for cl in cert.cnf().clauses() {
        cdcl.add_clause(cl);
    }
    assert_eq!(cdcl.solve(), sat_types::Status::Sat);
    let assignment: Vec<bool> = (0..cert.cnf().num_vars())
        .map(|v| cdcl.model_value(sat_types::Var::from_index(v).positive()).unwrap_or(false))
        .collect();
    let model = s.certified_model(&cert, &assignment).expect("certified model validates");
    assert_eq!(model.eval_bv(s.terms(), b0).and_then(|v| v.to_u64()), Some(0x3c));
}
