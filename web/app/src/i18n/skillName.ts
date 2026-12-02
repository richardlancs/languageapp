import { t } from './i18n';

/**
 * The one learner-facing name of a sound skill, used on every screen (Today, placement, Progress,
 * summary, drill header, why-chip, Reports, courses). A name is a short, localised phrase with an
 * example word: "Final D (as in bed)", "L and R (light / right)".
 *
 * Skill ids look like `phone:D@coda`, `contrast:L-R`, `stress:lexical`. Learners never see the id, an
 * ARPAbet code, or the words "coda", "cluster" or "onset": the templates live in `skillName.*`.
 */

/**
 * Consonants are named by their letters. Vowels (and ZH) have no single spelling learners share, and
 * their ARPAbet codes (IH, UW...) are jargon, so they are named by an example word instead.
 */
const LETTER: Record<string, string> = {
  B: 'B', CH: 'CH', D: 'D', DH: 'TH', F: 'F', G: 'G', HH: 'H', JH: 'J', K: 'K', L: 'L', M: 'M', N: 'N', NG: 'NG',
  P: 'P', R: 'R', S: 'S', SH: 'SH', T: 'T', TH: 'TH', V: 'V', W: 'W', Y: 'Y', Z: 'Z',
};

/** An example word for each sound anywhere in a word. */
const EXAMPLE: Record<string, string> = {
  AA: 'hot',
  AE: 'cat',
  AH: 'cup',
  AO: 'thought',
  AW: 'now',
  AY: 'time',
  B: 'bat',
  CH: 'chair',
  D: 'dog',
  DH: 'this',
  EH: 'bed',
  ER: 'bird',
  EY: 'face',
  F: 'fan',
  G: 'go',
  HH: 'hat',
  IH: 'sit',
  IY: 'sheep',
  JH: 'jump',
  K: 'key',
  L: 'light',
  M: 'man',
  N: 'night',
  NG: 'sing',
  OW: 'go',
  OY: 'boy',
  P: 'pen',
  R: 'red',
  S: 'sun',
  SH: 'ship',
  T: 'top',
  TH: 'think',
  UH: 'book',
  UW: 'food',
  V: 'very',
  W: 'wet',
  Y: 'yes',
  Z: 'zoo',
  ZH: 'vision',
};

/** Example words for a sound at the end of a word, in a consonant group, and so on. */
const CONTEXT_EXAMPLE: Record<string, string> = {
  'B@coda': 'cab',
  'D@coda': 'bed',
  'G@coda': 'bag',
  'K@coda': 'back',
  'L@coda': 'feel',
  'N@coda': 'sun',
  'NG@coda': 'sing',
  'P@coda': 'cup',
  'R@coda': 'car',
  'S@coda': 'bus',
  'T@coda': 'cat',
  'V@coda': 'love',
  'Z@coda': 'dogs',
  'L@onset': 'light',
  'R@onset': 'red',
  'D@cluster': 'friend',
  'S@cluster': 'stop',
  'T@cluster': 'street',
  'AH@unstressed': 'about',
};

/** A minimal pair for each contrast (first word has the first sound). */
const CONTRAST_EXAMPLE: Record<string, [string, string]> = {
  'AA-AH': ['hot', 'hut'],
  'AA-AO': ['cot', 'caught'],
  'AE-AA': ['cat', 'cot'],
  'AE-AH': ['cat', 'cut'],
  'CH-SH': ['chip', 'ship'],
  'DH-D': ['they', 'day'],
  'DH-Z': ['breathe', 'breeze'],
  'EH-AE': ['bed', 'bad'],
  'EY-EH': ['late', 'let'],
  'F-HH': ['fat', 'hat'],
  'F-P': ['fan', 'pan'],
  'IY-IH': ['sheep', 'ship'],
  'L-R': ['light', 'right'],
  'N-L': ['night', 'light'],
  'N-NG': ['sin', 'sing'],
  'OW-AO': ['boat', 'bought'],
  'P-B': ['pack', 'back'],
  'R-W': ['red', 'wed'],
  'S-SH': ['sea', 'she'],
  'S-Z': ['ice', 'eyes'],
  'TH-F': ['three', 'free'],
  'TH-S': ['think', 'sink'],
  'TH-T': ['three', 'tree'],
  'UW-UH': ['pool', 'pull'],
  'V-B': ['very', 'berry'],
  'V-W': ['vine', 'wine'],
  'Z-JH': ['raise', 'rage'],
  'ZH-JH': ['beige', 'badge'],
};

const clean = (p: string) => p.replace(/[0-2]$/, '').toUpperCase();
const letter = (p: string): string | undefined => LETTER[clean(p)];
const example = (p: string) => EXAMPLE[clean(p)] ?? '';

/** The localised, learner-friendly name of a skill id, always with an example word where one exists. */
export function skillName(skill: string | null | undefined): string {
  if (!skill) return '';
  const [kind, rest = ''] = skill.split(':');
  if (kind === 'contrast') {
    const [a, b = ''] = rest.split('@')[0].split('-');
    const [exA, exB] = CONTRAST_EXAMPLE[`${a}-${b}`] ?? [example(a), example(b)];
    const [la, lb] = [letter(a), letter(b)];
    if (la && lb) return t('skillName.contrast', { a: la, b: lb, exampleA: exA, exampleB: exB });
    return t('skillName.contrastWords', { exampleA: exA, exampleB: exB });
  }
  if (kind === 'phone') {
    const [p, where = ''] = rest.split('@');
    const values = { sound: letter(p) ?? '', example: CONTEXT_EXAMPLE[`${clean(p)}@${where}`] ?? example(p) };
    // Vowels: "The sound in cup" (only the unstressed vowel has its own name).
    if (!letter(p) && where !== 'unstressed') return t('skillName.sound', values);
    if (where === 'onset' || where === 'coda' || where === 'cluster' || where === 'unstressed') return t(`skillName.${where}`, values);
    return t('skillName.phone', values);
  }
  if (kind === 'stress') return rest === 'sentence' ? t('skillName.stressSentence') : t('skillName.stressLexical');
  if (kind === 'rhythm') return t('skillName.rhythm');
  return t('skillName.other');
}
