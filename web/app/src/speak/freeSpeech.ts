import { config } from '../config';
import type { FreeSpeechResult, FreeSpeechTask, FreeSpeechWord, Item } from '../api/types';
import { wordVerdict, type Verdict } from '../results/verdict';

/** Free-speech answers may run to 60 s in the UI (the API accepts 90 s). */
export const FREE_SPEECH_MAX_MS = 60_000;
/** MediaRecorder timeslice while streaming. */
export const STREAM_SLICE_MS = 250;

/** Verdict of one free-speech word; words without a score are "not sure", never an error. */
export function freeWordVerdict(w: FreeSpeechWord): Verdict {
  if (!w.score) return 'unsure';
  const v = w.score.phones.length ? wordVerdict(w.score) : 'unsure';
  if (v !== 'unsure') return v;
  const s = w.score.score_0_100;
  // With levels, "unjudged" is the scorer's own "not sure", so the word stays unsure unless it has no phones.
  if (w.score.phones.some((p) => p.level)) return 'unsure';
  const bands = config.freeSpeechBands;
  return s >= bands.good ? 'good' : s >= bands.close ? 'close' : 'miss';
}

/** Word indices inside a low-confidence region (shown greyed, labelled "not sure"). */
export function unsureWords(r: Pick<FreeSpeechResult, 'words' | 'low_confidence_regions'>): Set<number> {
  const out = new Set<number>();
  r.words.forEach((w, i) => {
    if (!w.score) out.add(i);
  });
  for (const reg of r.low_confidence_regions) for (let i = reg.word_start; i < reg.word_end; i++) out.add(i);
  return out;
}

/** The words to practice: scored, clearly off, worst first (at most 3). */
export function focusWords(r: FreeSpeechResult): FreeSpeechWord[] {
  const unsure = unsureWords(r);
  return r.words
    .filter((w, i) => !unsure.has(i) && w.score && (freeWordVerdict(w) === 'miss' || freeWordVerdict(w) === 'close'))
    .sort((a, b) => (a.score?.score_0_100 ?? 0) - (b.score?.score_0_100 ?? 0))
    .slice(0, 3);
}

/** Item metadata for prompt items. `meta.task`, `meta.image_url` and `meta.image_alt` are optional extras. */
export interface PromptInfo {
  task: FreeSpeechTask;
  imageUrl: string | null;
  imageAlt: string | null;
}

export function promptInfo(item: Item): PromptInfo {
  const meta = item.meta as Item['meta'] & { task?: string; image_url?: string; image_alt?: string };
  const known: FreeSpeechTask[] = ['picture_description', 'open_question', 'interview_answer'];
  let task: FreeSpeechTask = known.includes(meta.task as FreeSpeechTask) ? (meta.task as FreeSpeechTask) : 'open_question';
  if (!meta.task && (meta.image_url || /^(pd|pic)-/.test(item.content_id))) task = 'picture_description';
  else if (!meta.task && /^(iq|int)-/.test(item.content_id)) task = 'interview_answer';
  return { task, imageUrl: meta.image_url ?? null, imageAlt: meta.image_alt ?? null };
}
