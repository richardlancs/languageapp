/**
 * Learners never see ARPAbet codes (IH, TH, AE...). This maps each code to the IPA symbol, the
 * US column of `content/phonemes.json` (`ipa_us`), except R, written `r` as in the usual broad
 * transcription of English (the file's `ɹ` is the exact phonetic symbol). Keep the two in step.
 */
const IPA_US: Record<string, string> = { AA: 'ɑ', AE: 'æ', AH: 'ʌ', AO: 'ɔ', AW: 'aʊ', AY: 'aɪ', B: 'b', CH: 'tʃ', D: 'd', DH: 'ð', EH: 'ɛ', ER: 'ɝ', EY: 'eɪ', F: 'f', G: 'ɡ', HH: 'h', IH: 'ɪ', IY: 'i', JH: 'dʒ', K: 'k', L: 'l', M: 'm', N: 'n', NG: 'ŋ', OW: 'oʊ', OY: 'ɔɪ', P: 'p', R: 'r', S: 's', SH: 'ʃ', T: 't', TH: 'θ', UH: 'ʊ', UW: 'u', V: 'v', W: 'w', Y: 'j', Z: 'z', ZH: 'ʒ' };

/** An ARPAbet code (stress digit allowed) as a bare IPA symbol: `IH1` -> `ɪ`. Unknown codes are lower-cased. */
export function ipaOf(phone: string): string {
  const p = phone.replace(/[0-2]$/, '').toUpperCase();
  return IPA_US[p] ?? p.toLowerCase();
}

/** An ARPAbet code as a slash-wrapped IPA symbol: `IH1` -> `/ɪ/`. */
export function phoneIpa(phone: string): string {
  return `/${ipaOf(phone)}/`;
}

/** A run of ARPAbet codes ("TH IH NG K") as spaced IPA ("θ ɪ ŋ k"). */
export function phonesIpa(phones: string): string {
  return phones
    .split(/\s+/)
    .filter(Boolean)
    .map(ipaOf)
    .join(' ');
}
