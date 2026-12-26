/**
 * Shared typo-tolerant search helpers used across global search, graph search,
 * and project picker so every search understands `ё -> е`, prefixes, and typos.
 */

const WORD_SPLIT_RE = /[^\p{L}\p{N}]+/u;

export function normalizeSearchText(text: string): string {
  return text.toLowerCase().replaceAll("ё", "е");
}

export function tokenizeSearch(text: string): string[] {
  const norm = normalizeSearchText(text);
  const seen = new Set<string>();
  const tokens: string[] = [];
  for (const part of norm.split(WORD_SPLIT_RE)) {
    if (!part || seen.has(part)) continue;
    seen.add(part);
    tokens.push(part);
  }
  return tokens;
}

function maxEditDistance(queryLen: number): number {
  if (queryLen <= 3) return 0;
  if (queryLen <= 6) return 1;
  return 2;
}

/**
 * Optimal String Alignment (Damerau-Levenshtein with adjacent transpositions)
 * with early exit when distance exceeds `maxDist`.
 */
export function damerauLevenshteinBounded(
  a: string,
  b: string,
  maxDist: number,
): number {
  const alen = a.length;
  const blen = b.length;
  if (Math.abs(alen - blen) > maxDist) return maxDist + 1;
  if (alen === 0) return blen;
  if (blen === 0) return alen;

  let prevPrev = new Array<number>(blen + 1).fill(0);
  let prev = Array.from({ length: blen + 1 }, (_, i) => i);
  let curr = new Array<number>(blen + 1).fill(0);

  for (let i = 1; i <= alen; i++) {
    curr[0] = i;
    let rowMin = curr[0];
    const ca = a[i - 1];
    for (let j = 1; j <= blen; j++) {
      const cb = b[j - 1];
      const cost = ca === cb ? 0 : 1;
      let val = Math.min(prev[j] + 1, curr[j - 1] + 1, prev[j - 1] + cost);
      if (i > 1 && j > 1 && ca === b[j - 2] && a[i - 2] === cb) {
        val = Math.min(val, prevPrev[j - 2] + cost);
      }
      curr[j] = val;
      if (val < rowMin) rowMin = val;
    }
    if (rowMin > maxDist) return maxDist + 1;
    const tmp = prevPrev;
    prevPrev = prev;
    prev = curr;
    curr = tmp;
  }

  return Math.min(prev[blen], maxDist + 1);
}

function fuzzyMatchToken(query: string, target: string): number {
  if (!query || !target) return 0;
  if (query === target) return 1.0;
  if (query.length >= 2 && target.startsWith(query)) {
    return 0.84 + 0.12 * (query.length / target.length);
  }
  if (query.length >= 3 && target.includes(query)) {
    return 0.72 + 0.1 * (query.length / target.length);
  }

  const maxDist = maxEditDistance(query.length);
  if (maxDist === 0) return 0;

  if (Math.abs(query.length - target.length) <= maxDist) {
    const dist = damerauLevenshteinBounded(query, target, maxDist);
    if (dist <= maxDist) {
      return Math.max(0.35, 0.76 - 0.16 * dist);
    }
  }

  // Prefix edit distance: handles Russian endings + typo (e.g. "програмиров" vs "программирование")
  if (query.length >= 4 && target.length > query.length) {
    const prefixMax = query.length >= 8 ? 2 : 1;
    let best = prefixMax + 1;
    for (const end of [query.length, query.length + 1]) {
      if (end > target.length) continue;
      const dist = damerauLevenshteinBounded(query, target.slice(0, end), prefixMax);
      if (dist < best) best = dist;
    }
    if (best <= prefixMax) {
      return Math.max(0.3, 0.68 - 0.16 * best);
    }
  }

  return 0;
}

/**
 * Returns a positive relevance score if `text` matches `query` (exact, substring,
 * prefix, or typo-tolerant), or `0` when it does not match.
 * Multi-word queries require all tokens to match so results stay focused.
 */
export function fuzzyMatchScore(text: string, query: string): number {
  const qNorm = normalizeSearchText(query).trim();
  if (!qNorm) return 0;
  const tNorm = normalizeSearchText(text);
  if (!tNorm) return 0;

  if (tNorm === qNorm) return 2.0;
  if (tNorm.startsWith(qNorm)) return 1.6;
  if (tNorm.includes(qNorm)) return 1.3;

  const qTokens = tokenizeSearch(qNorm);
  if (qTokens.length === 0) return 0;
  const tTokens = tokenizeSearch(tNorm);
  if (tTokens.length === 0) return 0;

  let total = 0;
  for (const qt of qTokens) {
    let best = 0;
    for (const tt of tTokens) {
      const s = fuzzyMatchToken(qt, tt);
      if (s > best) best = s;
      if (best >= 1.0) break;
    }
    if (best === 0) return 0;
    total += best;
  }

  return total / qTokens.length;
}

/** Scores multiple fields of an item and returns the best match score (or combined multi-word match). */
export function fuzzyMatchAny(
  fields: ReadonlyArray<string | null | undefined>,
  query: string,
): number {
  const qNorm = normalizeSearchText(query).trim();
  if (!qNorm) return 0;

  let best = 0;
  const parts: string[] = [];
  for (const f of fields) {
    if (!f) continue;
    parts.push(f);
    const s = fuzzyMatchScore(f, qNorm);
    if (s > best) best = s;
  }
  if (best >= 1.3) return best;

  // Also allow multi-word queries split across fields (e.g. title + tag).
  const combinedScore = fuzzyMatchScore(parts.join(" "), qNorm) * 0.9;
  return Math.max(best, combinedScore);
}
