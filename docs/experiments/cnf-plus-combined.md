# Fresh development comparison: combined native routing

## Preregistration (before timing)

Use the exact same 275 parent IDs as [the original wide lane](cnf-hour-wide.md), regenerated from the pinned native original DIMACS files (not rescrambles of previous copies) with new variable/literal/clause orders 2677 and 2678, `flip=0`. No case changes after timing or repeat seeking a favorable order. Stop with input/setup receipt if a full combined implementation is not available by 23:49 CET; stop this slice by 00:03 CET.

The four arms are the pinned default Rust host and an exact twin, the last frozen pure-XOR+count composition from [the scratch study](cnf-hour-compose.md), and one frozen full combined router after implementation review. Compare the new architecture directly against the frozen composition as well as both host twins. All commands retain original proof writing and default Rust output (`-q` nowhere), same seed/repeat, same solver and fallback timeout, same exact DIMACS bytes. The C prefilter is scratch-only. No per-case dispatch based on outcome labels or filename.

One invocation per order, four arms interleaved with `sat-bench`'s existing instance-wise cyclic arm order, 13 workers, 3-second wall including proof writing, no inline checker. Execute under the global machine queue and a `taskset -c 0-12` mask: these are 13 disjoint physical cores on the Ryzen 9 9950X; their SMT siblings are logical CPUs 16–28 and are not in the mask. This constrains the batch, not individual arm placement; migration and unrelated system load remain possible. Verify the registered input matrix and recorded SHA-256 identities before scoring. Check all SAT models in the harness. Independently canonical-check each direct structural UNSAT plus asymmetric newly gained/lost UNSAT claims (on either experimental arm compared with either host or each other); reuse only a verified receipt with the same CNF and proof SHA-256. Other matching UNSAT claims stay explicitly unchecked. No secondary replay contributes primary time; penalize proof-inconclusive obligations as unresolved.

Use the same exploratory gate as the earlier wide trial: pooled net ≥+3 vs each host, positive net on both orders, ≥3% lower pooled PAR-2 vs both (6 s for unresolved), no wrong/divergent checked results, and at most two twin status discordances per order, all within 1 second of cutoff. No softening on affinity failure or cutoff noise. Report direct structural results separately from fallback flips, both family/status and overall costs, and new minus frozen composition. This is a bounded development diagnosis, not any claim of default promotion.

Setup receipt: all 275 compressed original SHA-256s matched
[`dev-race.tsv`](../../benchmarks/sets/dev-race.tsv), and 550 reproducible
plain copies retained their original DIMACS headers. Manifest SHA-256:
`42bee579e10599980acf5b60e5f539143d29646cbe9d4e8f71035a14042bfa00`;
materialization took 7.16 s elapsed. The launcher checks the actual mask,
every file digest, the executable SHA-256 and complete arm/module pins
before starting any timed worker. The fixed initial arm order is
`host,twin,compose,combined` for 2677 and `compose,combined,host,twin`
for 2678 (the harness then rotates within each input). Selective replay
uses 20 s per canonical checker with at most three workers, prioritizing
structural obligations, deduplicating by exact input and proof digest,
and retaining unresolved checks without widening the deadline.

## Implementation frozen at 23:44 CET

The only new arm is a scratch C build against the same pinned official
`dense-solver` static library. First it applies the frozen pure-XOR
signature and invokes the same `algebra-probe.py`/PGPBS service as
`compose`; otherwise it runs bounded native certified counting/Hall.
An accepted native row/group hint travels over stdin from an anonymous
memory-backed file to the pinned `cnf-hint.py --hint - --host HOST`
converter. The hint is untrusted: the converter checks it against the
same native CNF, then tries the existing closed-cover modular proof for
explicit-only evidence before its other clausal proof paths. Misses
exec the same Rust default with the original input and fresh proof
target. No cap resets and no published wrapper or host changes.

Executable SHA-256:

- Rust host and twin: `b0ddf49250e990e00882bd1b1cf1e08924a92e9e4b3cf01b4c568f8c35d459fa`
- Frozen composition: `02dcf0315ab83348143161e216541d6b739274f2718231cdb57237fcca4ad80e`
- Full combined: `0ac7aa08c18734aa2a316bab025966b017591985d9e287d06d2e229c33d067c2`
- `sat-bench`: `04c42e3fe7cf237b56d342881a03abe69f0a65b01421776418255ae73a46fefc`

The exact four command templates, CPU topology, converter/module and
PGPBS hashes are in the receipt. Complete pin-manifest SHA-256
`976c328aa2aca8695ae77982f65cb953c5e8cbca1fdafee74c2654ea50255795`.

## Infrastructure interruption

The original 2678 job stopped while retaining raw proof files with
`Disk quota exceeded (os error 122)` after 95.62 s; its incomplete JSONL
was quarantined and never scored. Order 2677 had completed, so it was
not repeated. The first queue runner inherited another lane's directory
on the same tmpfs; only this job's own unselected proof files were
pruned there, preserving all 20 selected proofs and recording their hashes.
The incomplete job's own proof scratch was discarded. Recovery uses
private `combined/tmp` on the same tmpfs and the same candidate/control
templates, inputs, budget, worker count and CPU mask. All arms still
write full proofs during timed runs. Removed proofs are scratch
artifacts, not a change to solver or verifier policy.

## Matched result: exploratory gate passed

All 2,200 registered cells matched exact CNF and command digests. Both
orders were positive, and the only host–twin status difference was
`c115ebee` on 2677: verified SAT at 2.929 s versus timeout. There were
no invalid results, label disagreements, or inconclusive selected proofs.

| Arm | Order 2677 decided / 275 | Order 2678 decided / 275 | Pooled SAT verified / UNSAT checked / UNSAT unchecked / timeout | Pooled PAR-2 all / SAT / UNSAT (s) | Solver wall / CPU (worker s) |
|---|---:|---:|---:|---:|---:|
| Host | 174 | 176 | 149 / 0 / 201 / 200 | 2.565 / 3.149 / 1.985 | 812.90 / 795.07 |
| Twin | 173 | 176 | 148 / 0 / 201 / 201 | 2.571 / 3.160 / 1.987 | 813.46 / 796.11 |
| Prior composition | 176 | 181 | 149 / 16 / 192 / 193 | 2.474 / 3.133 / 1.820 | 783.68 / 766.87 |
| Full combined | 180 | 182 | 150 / 23 / 189 / 188 | 2.429 / 3.128 / 1.735 | 774.21 / 756.95 |

Full combined net +12 / +13 versus the twins, with pooled PAR-2 lower
by 5.29% / 5.53%; +5 and −1.80% versus the prior composition. The table
counts retained matching UNSAT claims for tool-screen comparability, not
as independently checked conclusions. All 39 selected UNSAT cells
verified, using 25 distinct exact input/proof hash pairs.

The full arm directly returned 13 hinted UNSATs (five register-allocation
orders, four chessboard, two parity-games and two FPGA-routing) and 12
pure-XOR results (ten UNSAT and two SAT). The old composition directly
returned six Hall and 12 pure-XOR results. Both versions' XOR outputs
all verified. Four **new checked register-allocation answers** account
for most of the difference versus composition: `af1e84bc` and `b09585f2`
at both variable orders; every other arm timed out on them. Full-arm
proof-writing took 0.063–0.096 s and separate checker subprocess wall
0.044–0.107 s on those four. The other full-vs-composition differences
were three ordinary fallback cutoff flips: +2 (`ce9490fd`, `f0895a59`
on 2677), −1 (`7d22df95` on 2678). They are not structural wins.

On the 193 common ≤200 ms fallback decisions versus the prior
composition, work counters were identical 193/193 and median full-minus-old
wall was −0.396 ms (CPU −0.136 ms). Versus the host, ticks matched
194/194 and median wall surcharge was 3.121 ms. This supports unchanged
ordinary search work, not byte-identical traces or a deployment latency SLA.
The effect is concentrated in a few structure-rich sources; the two
orders are correlated and this does not promote a general default.

Locked elapsed wall: 126.77 + 126.20 s for the two matched batches,
plus 0.83 s for separate verification (2.145 checker-worker seconds).
The discarded attempt's 95.62 s is infrastructure cost, not a
performance sample. Measured and deployment binaries are distinct.

[Raw receipt archive](cnf-plus-combined-data.tar.xz), SHA-256
`ad36cfbe55d0b5f374a6bc45dc06c0a8d315f5ff79c6733b3e484654857efe1d`,
contains the exact matched JSONLs, manifest, source and module pins,
canonical proof receipts, commands, quarantine logs and family score.
It contains no source CNFs, proof files or binaries. To reproduce the
score without rerunning solvers, extract into a fresh directory and
run `uv run --no-project python DIRECTORY/adjudicate.py score`.

## Optional `--portfolio` entry point

Build the optional C router against the pinned v0.0.4 archive as in
[the router note](cnf-hour-router.md#build-and-experimental-contract).
Neither Cargo nor the default solver needs `dense-solver`, `uv` or
PGPBS. Supply absolute helper/tool paths explicitly:

```sh
"$ROUTER" --portfolio \
  "$(command -v uv)" "$REPO/scripts/cnf-hint.py" "$REPO/scripts/cnf-xor.py" \
  "$REPO/docs/experiments/2026-11-24-algebra-probe.py" "$PGPBS_SRC" \
  "$HOST" "$INPUT" "$FRESH_PROOF"
```

Use stable original CNF bytes, a private proof directory and a deadline
on the entire process group, e.g. `sat-bench run --proof-check` with a
trusted `drat-trim`. Independently check the final result; a dispatch
marker is not evidence. Provide a functioning `uv`, the repository
helper modules and the expected PGPBS source if exercising that
optional algebraic proof path; arbitrary replacement helper programs
are not a supported configuration. A missing/unlaunchable native
expert launcher falls back where the router can detect it; a broken
interpreter or incompatible module after `exec` can fail the invocation.
The XOR wrapper uses a private, resolved staging directory, supervises
no new process group, and removes its and the child's scratch on
normal completion or harness SIGTERM. Uncatchable SIGKILL is not a
cleanup guarantee. Existing `--scan`, `--hint`, `--bridge` and the
default counting entry point retain the previous routing policy;
`--portfolio --scan INPUT` explicitly inspects the added XOR dispatch.

Final integration binaries are not the earlier timed build. Shipping
native binary SHA-256
`87bb4f92d298aedf54c80f82ada88cce93b80f6559d25bda8dfda35e0aa219b8`;
XOR driver SHA-256
`f02b422017c5a57504dc367906efa7a8d75655f651c3e028fa5c38158c449f5e`.

The final build matched the measured dispatch code on all 550 exact
inputs. Narrow deployment smoke, not retiming:

| Exact case/order | Dispatch | Independent `sat-bench` verdict |
|---|---|---|
| `19a1b125` / 2677 | Pure XOR SAT | Model verified |
| `2e587b60` / 2677 | Pure XOR UNSAT | Canonical DRAT verified |
| `af1e84bc` / 2677 | Hinted register allocation | Canonical DRAT verified |
| `d01` / original | Unchanged host fallback | Model verified |

The final guard fixtures verified symlink/`..` proof placement, unavailable
launcher fallback, and group SIGTERM cleanup of both owned stage and
nested child scratch. A controlled slow probe also hit an actual
`sat-bench` wall deadline without leaving a staged proof or directory.
Final smoke JSONL SHA-256
`76fb0ef3cba0bbcb4dd1b0d19bbef6f537484e2f874f64699c59a07ea519feda`;
timeout JSONL
`b3580ed431220f72b1cdd49231e73e727b661519430bff93b2223f7de73c3228`.
