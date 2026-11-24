import Init.Data.BitVec.Bitblast
import Std

namespace TypedStudy

/-- A finite run of asserted cell facts implies the value at any index in the run.
No hypothesis constrains the rest of memory; `toNat` interprets the two address tests as unsigned. -/
theorem read_uniform_run {n b : Nat} (mem : BitVec n → BitVec b) (lo hi : Nat) (v : BitVec b)
    (cells : ∀ offset, offset < hi + 1 - lo → mem (BitVec.ofNat n (lo + offset)) = v)
    (i : BitVec n) (lower : lo ≤ i.toNat) (upper : i.toNat ≤ hi) : mem i = v := by
  have bound : i.toNat - lo < hi + 1 - lo := by omega
  have addr : lo + (i.toNat - lo) = i.toNat := by omega
  simpa [addr] using cells (i.toNat - lo) bound

/-- SMT signed remainder, *not* signed division; includes a zero divisor and MIN % -1. -/
theorem signExtend_srem {n w : Nat} (h : n ≤ w) (x y : BitVec n) :
    (x.signExtend w).srem (y.signExtend w) = (x.srem y).signExtend w := by
  apply BitVec.eq_of_toInt_eq
  simp only [BitVec.toInt_srem, BitVec.toInt_signExtend_of_le h]

end TypedStudy
