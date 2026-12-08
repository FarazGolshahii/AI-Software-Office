// Fractional board ranks (ADR: `board_rank` is a base-62 string compared byte-wise).
// The daemon computes the real rank; this one only places a card optimistically.

const DIGITS = '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz';

/** A rank strictly between `lo` and `hi` (either may be null for "no bound"). */
export function rankBetween(lo: string | null, hi: string | null): string {
  if (lo !== null && hi !== null && lo >= hi) return `${lo}V`;
  let out = '';
  let i = 0;
  let upper: string | null = hi;
  for (;;) {
    const a = lo !== null && i < lo.length ? DIGITS.indexOf(lo[i]) : 0;
    const b = upper !== null && i < upper.length ? DIGITS.indexOf(upper[i]) : DIGITS.length;
    if (b - a > 1) return out + DIGITS[Math.floor((a + b) / 2)];
    out += DIGITS[a];
    // The upper bound no longer constrains once this digit is below it.
    if (b - a === 1) upper = null;
    i++;
    if (i > 64) return `${out}V`;
  }
}
