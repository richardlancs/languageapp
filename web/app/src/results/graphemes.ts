/**
 * Letters for each sound of a word ("lemon" + L EH M AH N -> l, e, m, o, n), so learners see
 * spelling rather than ARPAbet codes. There is no grapheme alignment in the API, so this aligns
 * with a small table of common English spellings per phone and gives up (null) when the word does
 * not fit; the caller then falls back to a plain sound name.
 */
const SPELL: Record<string, string[]> = {
  AA: ['augh', 'ah', 'au', 'aw', 'a', 'o'],
  AE: ['a', 'ai'],
  AH: ['ou', 'oo', 'a', 'e', 'i', 'o', 'u'],
  AO: ['augh', 'ough', 'au', 'aw', 'oa', 'ou', 'a', 'o'],
  AW: ['ough', 'ou', 'ow'],
  AY: ['igh', 'eye', 'ie', 'ai', 'ei', 'ey', 'uy', 'i', 'y'],
  B: ['bb', 'b'],
  CH: ['tch', 'ch', 't'],
  D: ['dd', 'ed', 'd'],
  DH: ['th'],
  EH: ['ea', 'ai', 'ie', 'e', 'a'],
  ER: ['ear', 'our', 'er', 'ir', 'ur', 'or', 'ar', 'r'],
  EY: ['eigh', 'ai', 'ay', 'ei', 'ey', 'ea', 'a'],
  F: ['ph', 'ff', 'gh', 'f'],
  G: ['gg', 'gu', 'g'],
  HH: ['wh', 'h'],
  IH: ['ui', 'i', 'y', 'e'],
  IY: ['ee', 'ea', 'ie', 'ei', 'ey', 'e', 'y', 'i'],
  JH: ['dge', 'dg', 'ge', 'j', 'g'],
  K: ['ck', 'ch', 'qu', 'cc', 'c', 'k', 'q'],
  L: ['ll', 'le', 'l'],
  M: ['mm', 'mb', 'm'],
  N: ['nn', 'kn', 'gn', 'n'],
  NG: ['ng', 'n'],
  OW: ['ough', 'oa', 'ow', 'oe', 'ou', 'o'],
  OY: ['oi', 'oy'],
  P: ['pp', 'p'],
  R: ['rr', 'wr', 'r'],
  S: ['ss', 'sc', 'ce', 'se', 's', 'c'],
  SH: ['sh', 'ti', 'ci', 'ch', 's'],
  T: ['tt', 'ed', 't'],
  TH: ['th'],
  UH: ['oo', 'ou', 'u'],
  UW: ['ough', 'oo', 'ue', 'ew', 'ui', 'ou', 'u', 'o'],
  V: ['ve', 'v'],
  W: ['wh', 'w', 'u'],
  Y: ['y', 'i'],
  Z: ['zz', 'se', 'ze', 'z', 's'],
  ZH: ['si', 's', 'g'],
};

export function alignGraphemes(word: string, phones: string[]): string[] | null {
  const letters = word.toLowerCase().replace(/[^a-z]/g, '');
  const ps = phones.map((p) => p.replace(/[0-2]$/, '').toUpperCase());
  const out: string[] = [];
  const go = (i: number, j: number): boolean => {
    if (j === ps.length) {
      if (i === letters.length) return true;
      // A silent final "e" ("lime", "rice") belongs to the last sound.
      if (letters.slice(i) === 'e' && out.length) {
        out[out.length - 1] += 'e';
        return true;
      }
      return false;
    }
    // "x" spells K + S.
    if (ps[j] === 'K' && ps[j + 1] === 'S' && letters[i] === 'x') {
      out.push('x', '');
      if (go(i + 1, j + 2)) return true;
      out.splice(-2);
    }
    for (const g of SPELL[ps[j]] ?? []) {
      if (!letters.startsWith(g, i)) continue;
      out.push(g);
      if (go(i + g.length, j + 1)) return true;
      out.pop();
    }
    return false;
  };
  return ps.length && go(0, 0) ? out : null;
}
