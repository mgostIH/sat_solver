# Scratch composition: native counting + pure XOR

**Preregistered 23:27 CET.** Use exactly the 275 eligible development parent IDs from the [wider counting study](cnf-hour-wide.md), with fresh variable/literal/clause orders 1010 and 1011 (550 inputs). Compare four arms in the same locked `sat-bench` batch: the pinned default Rust host, an exact twin, the final native count/Hall router, and a scratch C derivative adding the pure-XOR route. No `-q`; `--jobs 13 --timeout 2 --keep-proofs`, without inline checking. The two-second wall includes parsing, search, output and proof writing; no renewed budget on an expert miss. The exact source/input digests are in the scratch receipts.

The optional XOR path accepts only a strictly parsed CNF within 20,000 declared variables and 50,000 clauses, all widths 1–6. For each width `k >= 2` the clause count must be a multiple of `2^(k-1)`, and overall positive and negative literal counts at that width must agree. This cheap necessary screen permits units, rejects noisy XOR, and by itself proves nothing. Native `ds_reason_xor` must then report full clause coverage and a definitive outcome. The scratch bridge executes the unchanged [algebra probe](2026-11-24-algebra-probe.py) with the exact original bytes and existing pinned PGPBS source. The probe's result must agree with the dispatch verdict; only its model or a nonempty proof staged privately and linked into the fresh proof path is forwarded. Otherwise the bridge execs the unchanged host with the same original input/proof arguments. Neither the signature nor native detector verdict is accepted as evidence.

`Sat-bench` independently checks every SAT model against the exact CNF. The proof lane checks retained proofs against exact source digests with `sat-bench check-proof --timeout 12`; up to three verifier workers and no substitution of replay costs into race timings. Required checks: every direct structural UNSAT, every new UNSAT relative to either host, and comparator UNSAT when needed to adjudicate a lost answer. Inconclusive proofs do not count as checked coverage; unrelated matching UNSAT claims remain unchecked. Gate: net at least +3 and pooled PAR-2 at least 3% lower versus both twins, positive net on each order, no wrong/divergent answers, and at most two twin discordances/order all within 1 s of cutoff. Compare to count-only separately. Nothing is promoted or shipped.

Before scoring, the first jobs were quarantined because they paired the pre-hardening count binary with the hardened scratch derivative. Matched jobs change only the count comparator to the final hardened router, with identical non-XOR policies. The queue runner expired during the first launch on order 1011; that incomplete log was quarantined and no results from it scored. The complete 1010 receipt is used once. A whole valid two-order result, or clearly labelled partial/negative evidence, is the stop rule at 23:35 CET.

The frozen input digest manifest is SHA-256
`bb8729310d93857b97387f99012196f3c603d7805036caef983a955b5dab44a0`.
Binary SHA-256: hardened count
`5babb0f51e21400d23328a8d2ddb66a9c62d37cf205b0946e38db8f68b4cdc8b`;
scratch compose `02dcf0315ab83348143161e216541d6b739274f2718231cdb57237fcca4ad80e`.
The unmodified algebra probe is
`7aa7eafb56ce6cb947660719d0dae29f23b4a7e6e1e086c08413da6506acae09`;
the manifest of the 11 existing PGPBS source files is
`3a85547bfff8e58dc74334324fb13abb33cd88c17043f342f3f7273c2bb245af`.

## Outcome: twin-noise gate failed

All 2,200 matched timing cells completed. The registered gate **fails**
regardless of selective replay: on order 1010 the identical hosts
disagreed on four case statuses (allowed ≤2 per order), even though
their total counts match. The successful side of each discordance
took 1.659–1.998 s. The 1011 twins agreed. This is not a broad speedup.

| Arm | 1010 SAT / UNSAT claims / timeouts | 1011 SAT / UNSAT claims / timeouts | Pooled claim-based PAR-2 (s) |
|---|---:|---:|---:|
| Host | 58 / 94 / 123 | 59 / 96 / 120 | 1.960669 |
| Twin | 59 / 93 / 123 | 59 / 96 / 120 | 1.960190 |
| Count/Hall | 60 / 94 / 121 | 59 / 98 / 118 | 1.941308 |
| Composed | 59 / 98 / 118 | 61 / 99 / 115 | 1.886558 |

SAT cells in this table have independent model checks. The UNSAT counts
are **raw timed claims**, not homogeneous checked coverage. The composed
arm claimed three more answers than count on each copy, with roughly
2.8% lower claim-based pooled PAR-2; the full gate does not pass.
Scan-only routing nominated the same six source cases on both orders
(one SAT, five UNSAT), not twelve independent sources. Locked matched
jobs elapsed 93.17 and 95.04 s, not including selective proof checks.
Raw proof files and the unshipped experiment wrapper remain in scratch.

Selective verification completed: 22 DRAT receipts accepted, seven
inconclusive, none rejected. All ten pure-XOR UNSAT cells verified,
and both pure-XOR SAT cells had independently checked models. Nine of
these twelve cells were missed by **all three** other arms (five on
1010; four on 1011). Thus the narrow component effect is real even
though the broad gate is invalid. Pure-XOR producer wall ranged
0.074–0.180 s in these timed batches. Penalizing selective inconclusive
proofs as unsolved gives pooled PAR-2 1.96846/1.96845/1.94917/1.89071 s
for host/twin/count/composed; other unrelated matching UNSAT claims
remain unchecked. No invalid answers or label conflicts were observed.

Reproduction and raw logs, with neither inputs nor proof files:
[Tracked composition receipts](cnf-hour-compose-data.tar.xz), SHA-256
`225bb21ff61ee84a8589515dccbfb6eec12b8230bbc17e281ffb0ec2b0d88467`.
