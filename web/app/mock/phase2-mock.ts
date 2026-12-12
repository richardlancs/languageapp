/**
 * Stateful stand-in for the Phase 2 backend (sessions, placement, progress, prosody, coach), used
 * by the Vite mock plugin when MOCK=1. Prism can only return static examples, so the engine-driven
 * flow (next item, placement answers, end summary) and per-attempt results live here.
 *
 * One learner per dev server; state resets on register/login. A mock clock (`/__mock/clock`)
 * lets tests jump ahead through a 10-minute session.
 */
import { randomUUID } from 'node:crypto';
import type { IncomingMessage, ServerResponse } from 'node:http';
import type { components } from '../src/api/schema';

type S = components['schemas'];
type Item = S['Item'];
type ScoringResult = S['ScoringResult'];
type ChoiceReason = S['ChoiceReason'];
type WsExample = { type: string; id: string; ts: string; payload: Record<string, unknown> };
export type Scenario = 'scored' | 'scoring_timeout' | 'ws_silent' | 'coach_off';

/** Items the mock engine serves. The first matches the Item example in openapi.yaml. */
const word = (w: string, us: string[]) => ({ word: w, us, uk: us });
function item(
  id: string,
  content_id: string,
  type: Item['type'],
  text: string,
  words: { word: string; us: string[]; uk: string[] }[],
  skill: string,
  target: S['Phoneme'][],
  contrast: { a: S['Phoneme']; b: S['Phoneme'] | null; position?: string } | null,
  level: S['CefrLevel'],
): Item {
  const phones = words.map((w) => w.us.join(' ')).join(type === 'minimal_pair' ? ' / ' : ' ');
  return {
    id,
    content_id,
    type,
    text,
    phones,
    phones_uk: phones,
    words,
    meta: { target_phonemes: target, contrast, uk_needs_review: true },
    skills: [skill],
    primary_skill: skill,
    level,
    l1_tags: ['zh', 'yue', 'ja', 'ko', 'vi'],
    reference_audio: [],
  };
}

export const BANK: Item[] = [
  item('2b1f0c8e-6a8d-4f5e-9a51-1c2d3e4f5a6b', 'mp-th-s-0001', 'minimal_pair', 'think / sink',
    [word('think', ['TH', 'IH1', 'NG', 'K']), word('sink', ['S', 'IH1', 'NG', 'K'])], 'contrast:TH-S', ['TH', 'S'], { a: 'TH', b: 'S', position: 'onset' }, 'A2'),
  item('a1000000-0000-4000-8000-000000000002', 'mp-l-r-0001', 'minimal_pair', 'light / right',
    [word('light', ['L', 'AY1', 'T']), word('right', ['R', 'AY1', 'T'])], 'contrast:L-R', ['L', 'R'], { a: 'L', b: 'R', position: 'onset' }, 'A2'),
  item('a1000000-0000-4000-8000-000000000003', 'w-photograph-0001', 'word', 'photograph',
    [word('photograph', ['F', 'OW1', 'T', 'AH0', 'G', 'R', 'AE2', 'F'])], 'stress:lexical', ['F'], null, 'B1'),
  item('a1000000-0000-4000-8000-000000000004', 's-coffee-0001', 'sentence', "I'd like a coffee, please.",
    [word("I'd", ['AY1', 'D']), word('like', ['L', 'AY1', 'K']), word('a', ['AH0']), word('coffee', ['K', 'AO1', 'F', 'IY0']), word('please', ['P', 'L', 'IY1', 'Z'])],
    'stress:sentence', ['L', 'F'], null, 'A2'),
  item('a1000000-0000-4000-8000-000000000005', 'w-very-0001', 'word', 'very',
    [word('very', ['V', 'EH1', 'R', 'IY0'])], 'phone:V', ['V'], null, 'A2'),
  item('a1000000-0000-4000-8000-000000000006', 'w-banana-0001', 'word', 'banana',
    [word('banana', ['B', 'AH0', 'N', 'AE1', 'N', 'AH0'])], 'stress:lexical', ['AE'], null, 'A2'),
];
/** Nuclear-stress word per sentence item (what `meta.sentence_stress` will carry in draft.2). */
const NUCLEAR: Record<string, number> = { 's-coffee-0001': 3 };

const SKILL_NAMES: Record<string, string> = {
  'contrast:TH-S': 'TH vs S',
  'contrast:L-R': 'L vs R',
  'stress:lexical': 'Word stress',
  'stress:sentence': 'Sentence stress',
  'phone:V': 'The V sound',
  'phone:TH': 'The TH sound',
};
const PLACEMENT_FOCUS = ['contrast:L-R', 'phone:TH', 'stress:lexical'];
const PLACEMENT_ITEMS = 4;

const WHY: Record<ChoiceReason, (label: string) => string> = {
  focus: (l) => `${l} is one of your focus sounds today.`,
  review: (l) => `A quick review of ${l} before it fades.`,
  progression: (l) => `You're ready for a slightly harder ${l} item.`,
  retry: (l) => `Let's try ${l} once more while it's fresh.`,
  explore: (l) => `Something new, to see how you do with ${l}.`,
  placement: () => 'This helps us find your focus sounds.',
};
const SESSION_REASONS: ChoiceReason[] = ['focus', 'review', 'progression', 'retry', 'explore'];

interface MockAttempt {
  id: string;
  n: number;
  itemId: string;
  sessionId: string | null;
  createdAt: number;
  scoredAt: number;
  failed: boolean;
  result: ScoringResult;
  feedback: S['FeedbackTip'][];
  coach: string | null;
  coachAt: number;
}
interface MockStep {
  item: Item;
  /** Lesson sessions: the lesson's sound and sentence instead of the item's own skill. */
  label?: MockLessonLabel;
  reason: ChoiceReason;
  served_at: number;
  attempt_id: string | null;
  overall: number | null;
  skipped: boolean;
}
interface MockSession {
  id: string;
  kind: S['SessionKind'];
  status: S['SessionStatus'];
  budget_s: number;
  target_items: number;
  started: number;
  ended: number | null;
  steps: MockStep[];
  before: Record<string, number>;
  summary: S['SessionSummary'] | null;
  /** Set for lesson sessions (courses-mock.ts): the planned queue served in order. */
  lesson?: MockLessonBinding;
}
/** What `courses-mock.ts` hands over when it starts a lesson session. */
export interface MockLessonLabel {
  skill: string;
  reason: ChoiceReason;
  why: string;
}
export interface MockLessonBinding {
  ref: S['SessionLesson'];
  queue: Item[];
  /** Same length as `queue`: what each pick is reported as. */
  labels?: MockLessonLabel[];
  focus: string[];
  /** Called once on end with the scored overall scores and whether every planned item was answered. */
  onEnd: (scores: number[], allAnswered: boolean) => S['LessonOutcome'];
}
interface MockSkill {
  p: number;
  unc: number;
  attempts: number;
  last: number | null;
  history: { day: string; p: number; attempts: number }[];
}

const iso = (ms: number) => new Date(ms).toISOString();
const day = (ms: number) => iso(ms).slice(0, 10);
const DAY_MS = 86_400_000;

function send(res: ServerResponse, status: number, body: unknown) {
  res.statusCode = status;
  res.setHeader('Content-Type', 'application/json');
  res.end(JSON.stringify(body));
}
function problem(res: ServerResponse, status: number, code: string, title: string, detail: string | null = null) {
  res.statusCode = status;
  res.setHeader('Content-Type', 'application/problem+json');
  res.end(JSON.stringify({ type: `https://clearspeak.app/problems/${code}`, title, status, code, detail, instance: null, errors: [] }));
}
function readBody(req: IncomingMessage): Promise<Buffer> {
  return new Promise((resolve) => {
    const chunks: Buffer[] = [];
    req.on('data', (c: Buffer) => chunks.push(c));
    req.on('end', () => resolve(Buffer.concat(chunks)));
  });
}
async function readJson(req: IncomingMessage): Promise<Record<string, unknown>> {
  try {
    return JSON.parse(String(await readBody(req)) || '{}') as Record<string, unknown>;
  } catch {
    return {};
  }
}
function multipartField(body: string, name: string): string | null {
  const m = new RegExp(`name="${name}"\\r\\n(?:[^\\r\\n]+\\r\\n)*\\r\\n([^\\r\\n]*)`).exec(body);
  return m ? m[1] : null;
}

const strip = (p: string) => p.replace(/[0-2]$/, '') as S['Phoneme'];
const isVowel = (p: string) => /[0-2]$/.test(p);

/** A deterministic scored result for any bank item; `n` varies which sound slips. */
export function synthResult(it: Item, attemptId: string, n: number): ScoringResult {
  let t = 120;
  const target = it.meta.target_phonemes[0];
  let slipped = false;
  const words = it.words.map((w, wi) => {
    const per = 110;
    const start = t;
    const phones = w.us.map((raw) => {
      const expected = strip(raw);
      const s = t;
      t += per;
      let p: S['PhoneScore'] = { expected, recognized: expected, start_ms: s, end_ms: t, gop: -0.5, score_0_100: 88, error: null, confidence: 0.8, level: null, p_accented: null, p_wrong: null };
      if (!slipped && expected === target && wi === 0) {
        slipped = true;
        // Stress pairs use digit patterns in `b`; only phoneme contrasts make a substitution.
        const b = it.meta.contrast?.position === 'stress' ? null : it.meta.contrast?.b ?? null;
        const sub = b as S['PhoneScore']['recognized'];
        p =
          n % 2 === 0 && sub
            ? { ...p, recognized: sub, score_0_100: 22, gop: -3.1, error: 'substitution', confidence: 0.86, level: null, p_accented: null, p_wrong: null }
            : { ...p, recognized: expected, score_0_100: 61, gop: -1.6, error: 'distortion', confidence: 0.7, level: null, p_accented: null, p_wrong: null };
      }
      return p;
    });
    const end = t;
    t += 150;
    const vowels = w.us.map((p, i) => [p, i] as const).filter(([p]) => isVowel(p));
    let stress: S['StressScore'] | null = null;
    if (vowels.length >= 2) {
      const expected = vowels.findIndex(([p]) => p.endsWith('1'));
      const detected = n % 2 === 0 ? (expected + 1) % vowels.length : expected;
      stress = { expected_syllable: expected, detected_syllable: detected, correct: expected === detected, syllable_count: vowels.length, confidence: 0.82 };
    }
    const score = Math.round(phones.reduce((a, p) => a + p.score_0_100, 0) / phones.length);
    return { text: w.word, start_ms: start, end_ms: end, score_0_100: score, stress, phones };
  });
  const overall = Math.round(words.reduce((a, w) => a + w.score_0_100, 0) / words.length) - (n % 3) * 4;
  const poly = words.filter((w) => w.stress);
  const nuclear = NUCLEAR[it.content_id];
  return {
    attempt_id: attemptId,
    model_version: 'scoring-v1.0.0',
    audio_quality: { snr_db: 24.5, clipped: false, too_short: false },
    words,
    prosody: {
      score_0_100: 70 + (n % 3) * 5,
      rhythm_npvi: 41.5,
      intonation_0_100: 72,
      lexical_stress_0_100: poly.length ? Math.round((100 * poly.filter((w) => w.stress?.correct).length) / poly.length) : null,
      sentence_stress_0_100: nuclear !== undefined ? (n % 2 === 0 ? 40 : 90) : null,
      rhythm_0_100: 64,
      reference_npvi: 57.2,
    },
    overall_0_100: Math.max(0, Math.min(100, overall)),
    utterance_check: null,
    strictness: null,
  };
}

/** Pitch contour and syllables derived from the result's word timings. */
export function synthProsody(it: Item | undefined, r: ScoringResult, n: number): S['ProsodyDetail'] {
  const frame = 10;
  const last = r.words[r.words.length - 1];
  const frames = Math.ceil(((last?.end_ms ?? 500) + 100) / frame);
  const learner: (number | null)[] = [];
  const reference: (number | null)[] = [];
  const total = frames * frame;
  for (let f = 0; f < frames; f++) {
    const ms = f * frame;
    const w = r.words.find((x) => ms >= x.start_ms && ms < x.end_ms);
    if (!w) {
      learner.push(null);
      reference.push(null);
      continue;
    }
    const x = ms / total;
    const local = (ms - w.start_ms) / Math.max(1, w.end_ms - w.start_ms);
    const bump = Math.sin(Math.PI * local);
    // The reference falls at the end of the utterance; the learner's contour stays flatter.
    reference.push(Math.round((200 + 35 * bump - 45 * x * x) * 10) / 10);
    learner.push(Math.round((185 + 14 * bump + (n % 2 === 0 ? 20 * x : -10 * x)) * 10) / 10);
  }
  const syllables: S['SyllableProsody'][] = [];
  r.words.forEach((w, wi) => {
    const src = it?.words[wi]?.us ?? w.phones.map((p) => p.expected);
    const vowels = src.filter(isVowel);
    const count = Math.max(1, vowels.length);
    const len = (w.end_ms - w.start_ms) / count;
    const detected = w.stress ? w.stress.detected_syllable : vowels.findIndex((p) => p.endsWith('1'));
    for (let s = 0; s < count; s++) {
      const digit = Number(vowels[s]?.slice(-1) ?? 1) as 0 | 1 | 2;
      syllables.push({
        word_index: wi,
        syllable_index: s,
        start_ms: Math.round(w.start_ms + s * len),
        end_ms: Math.round(w.start_ms + (s + 1) * len),
        expected_stress: digit,
        prominence: count === 1 ? 1 : s === detected ? 0.6 : Math.round((0.4 / (count - 1)) * 100) / 100,
        detected_primary: s === Math.max(0, detected),
      });
    }
  });
  const nuclear = it ? NUCLEAR[it.content_id] : undefined;
  return {
    attempt_id: r.attempt_id,
    model_version: 'prosody-v1.0.0',
    frame_ms: frame,
    learner_f0_hz: learner,
    reference_f0_hz: reference,
    syllables,
    nuclear_stress:
      nuclear !== undefined
        ? { expected_word_index: nuclear, detected_word_index: n % 2 === 0 ? nuclear + 1 : nuclear, correct: n % 2 !== 0 }
        : null,
  };
}

/**
 * Mock coach copy. It follows the per-sound verdicts the results screen shows (good, almost,
 * different, missing), so the coach never calls a word "clear" while one of its sounds is "almost".
 */
function coachText(it: Item | undefined, r: ScoringResult): string {
  const weak = r.words.flatMap((w) => w.phones.map((p) => ({ w, p }))).find(({ p }) => p.error);
  if (!weak) return `Nice, clear "${r.words.map((w) => w.text).join(' ')}". Keep the same relaxed pace next time.`;
  // Praise only a word that really was clear, and never the word being corrected.
  const good = r.words.find((w) => w !== weak.w && w.phones.every((p) => !p.error));
  const lead = good ? `Nice, clear "${good.text}". ` : '';
  const { w, p } = weak;
  switch (p.error) {
    case 'distortion':
      return `${lead}Close! Your ${p.expected} in "${w.text}" was nearly there. Listen to the example, then try once more.`;
    case 'deletion':
      return `${lead}In "${w.text}", the ${p.expected} sound was missing. Say it slowly once, then at normal speed.`;
    default: {
      const said = p.recognized && p.recognized !== p.expected ? ` You said ${p.recognized}.` : '';
      const tip = it?.meta.contrast ? 'Say both words slowly and feel where your tongue starts.' : 'Listen to the example once more, then copy its rhythm.';
      return `${lead}In "${w.text}", aim for ${p.expected}.${said} ${tip}`;
    }
  }
}

export function createPhase2Mock({ broadcast, examples }: { broadcast: (frame: WsExample) => void; examples: () => { status: WsExample[]; result: WsExample[] } }) {
  let offsetMs = 0;
  const now = () => Date.now() + offsetMs;
  let scenario: Scenario = 'scored';
  let attempts = new Map<string, MockAttempt>();
  let sessions = new Map<string, MockSession>();
  let placement: { id: string; answered: string[]; step: MockStep | null; result: S['PlacementResult'] | null } | null = null;
  let skills = new Map<string, MockSkill>();
  let counter = 0;
  /** Items other mocks add (courses-mock.ts lesson items), served like BANK items. */
  const extra: Item[] = [];
  const findItem = (id: string) => BANK.find((b) => b.id === id) ?? extra.find((b) => b.id === id);
  /** Practice minutes per earlier day, so the streak and calendar have something to show. */
  let pastDays: { date: string; attempts: number; minutes: number }[] = [];

  /** "new": a learner who just signed up (no history); "returning": 42 earlier recordings and a 9-day best. */
  let profile: 'new' | 'returning' = 'returning';
  const history = () => (profile === 'returning' ? { total: 42, week: 34, best: 9 } : { total: 0, week: 0, best: 0 });

  function reset(next: 'new' | 'returning' = 'returning') {
    profile = next;
    offsetMs = 0;
    attempts = new Map();
    sessions = new Map();
    placement = null;
    skills = new Map();
    counter = 0;
    const t = now();
    pastDays =
      profile === 'returning'
        ? [
            { date: day(t - 9 * DAY_MS), attempts: 8, minutes: 6 },
            { date: day(t - 2 * DAY_MS), attempts: 14, minutes: 9 },
            { date: day(t - DAY_MS), attempts: 20, minutes: 12 },
          ]
        : [];
  }
  reset();

  function skill(id: string): MockSkill {
    let s = skills.get(id);
    if (!s) {
      const t = now();
      const base = PLACEMENT_FOCUS.includes(id) ? 0.28 : 0.55;
      s = {
        p: base,
        unc: 0.3,
        attempts: 0,
        last: null,
        history: [6, 4, 2].map((d, i) => ({ day: day(t - d * DAY_MS), p: Math.max(0.05, base - 0.08 + i * 0.03), attempts: 3 })),
      };
      skills.set(id, s);
    }
    return s;
  }

  function evidence(it: Item, score: number) {
    for (const id of it.skills) {
      const s = skill(id);
      s.p = Math.min(0.97, Math.max(0.03, s.p + 0.06 * (score / 100 - 0.45)));
      s.unc = Math.max(0.05, s.unc * 0.85);
      s.attempts++;
      s.last = now();
      const today = day(now());
      const h = s.history.find((x) => x.day === today);
      if (h) {
        h.p = s.p;
        h.attempts++;
      } else s.history.push({ day: today, p: s.p, attempts: 1 });
    }
  }

  function createAttempt(itemId: string, sessionId: string | null): MockAttempt | null {
    const it = findItem(itemId);
    if (!it) return null;
    const n = counter++;
    const id = randomUUID();
    const t = now();
    // The think/sink item keeps the WebSocket example result (the Phase 1 tests rely on it).
    const ex = examples().result[0]?.payload as { result: ScoringResult; feedback: S['FeedbackTip'][] } | undefined;
    const useExample = it.content_id === 'mp-th-s-0001' && ex;
    const result: ScoringResult = useExample ? { ...ex.result, attempt_id: id } : synthResult(it, id, n);
    const feedback: S['FeedbackTip'][] = useExample
      ? ex.feedback
      : result.words.flatMap((w, wi) =>
          w.phones.flatMap((p, pi) =>
            p.error ? [{ skill_id: `phone:${p.expected}`, word_index: wi, phone_index: pi, severity: 'major' as const, message: `Listen to the example and copy the ${p.expected} sound.` }] : [],
          ),
        );
    const a: MockAttempt = {
      id,
      n,
      itemId,
      sessionId,
      createdAt: t,
      scoredAt: t + 900,
      failed: scenario === 'scoring_timeout',
      result,
      feedback,
      coach: scenario === 'coach_off' ? null : coachText(it, result),
      coachAt: t + 2200,
    };
    attempts.set(id, a);
    return a;
  }

  function scheduleWs(a: MockAttempt) {
    if (scenario === 'ws_silent') return;
    const frame = (type: string, payload: Record<string, unknown>): WsExample => ({ type, id: randomUUID(), ts: new Date().toISOString(), payload });
    setTimeout(() => broadcast(frame('attempt.status', { attempt_id: a.id, status: 'scoring', failure: null })), 300);
    if (a.failed) {
      const failure = (examples().status[1]?.payload as { failure?: unknown } | undefined)?.failure ?? { code: 'scoring_timeout', detail: 'Scoring took too long.', retryable: true };
      setTimeout(() => broadcast(frame('attempt.status', { attempt_id: a.id, status: 'failed', failure })), 900);
      return;
    }
    setTimeout(() => broadcast(frame('attempt.result', { attempt_id: a.id, result: a.result, feedback: a.feedback })), 900);
    if (!a.coach) return;
    // Stream the coach after the scores: a few deltas, then coach.done with the full text.
    const parts = a.coach.match(/[^.]+\.?\s*/g) ?? [a.coach];
    parts.forEach((p, i) =>
      setTimeout(() => broadcast(frame('coach.delta', { attempt_id: a.id, seq: i, text_delta: p, done: i === parts.length - 1 })), 1300 + i * 300),
    );
    setTimeout(() => broadcast(frame('coach.done', { attempt_id: a.id, text: a.coach, source: 'llm' })), 1300 + parts.length * 300);
  }

  function attemptView(a: MockAttempt): S['Attempt'] {
    const scored = now() >= a.scoredAt || scenario === 'ws_silent';
    const status: S['AttemptStatus'] = a.failed && scored ? 'failed' : scored ? 'scored' : 'scoring';
    return {
      id: a.id,
      item_id: a.itemId,
      session_id: a.sessionId,
      status,
      created_at: iso(a.createdAt),
      updated_at: iso(now()),
      failure: status === 'failed' ? { code: 'scoring_timeout', detail: 'Scoring took too long. Please try again.', retryable: true } : null,
      result: status === 'scored' ? a.result : null,
      feedback: status === 'scored' ? a.feedback : [],
    };
  }

  function choice(step: MockStep): S['ItemChoice'] {
    if (step.label) {
      return { item_id: step.item.id, content_id: step.item.content_id, skill_id: step.label.skill, reason: step.label.reason, why: step.label.why, expected_success: 0.7, gain: 0.4 };
    }
    const sk = step.item.primary_skill ?? step.item.skills[0];
    return {
      item_id: step.item.id,
      content_id: step.item.content_id,
      skill_id: sk,
      reason: step.reason,
      why: WHY[step.reason](SKILL_NAMES[sk] ?? sk),
      expected_success: 0.7,
      gain: 0.4,
    };
  }

  function sessionView(s: MockSession): S['Session'] {
    return {
      session_id: s.id,
      kind: s.kind,
      status: s.status,
      time_budget_s: s.budget_s,
      target_items: s.target_items,
      focus_skills: s.lesson?.focus ?? placement?.result?.focus_skills ?? [],
      review_skills: s.lesson ? [] : ['phone:V'],
      steps: s.steps.map((st) => ({
        item_id: st.item.id,
        skill_id: st.item.primary_skill ?? st.item.skills[0],
        reason: st.reason,
        served_at: iso(st.served_at),
        attempt_id: st.attempt_id,
        overall_0_100: st.overall,
        utterance_check: null,
        strictness: null,
        skipped: st.skipped,
      })),
      started_at: iso(s.started),
      ended_at: s.ended ? iso(s.ended) : null,
      lesson: s.lesson?.ref ?? null,
    };
  }

  /** Attach scored session attempts to their steps (what the engine-learner consumer does). */
  function settle(s: MockSession) {
    for (const st of s.steps) {
      if (st.attempt_id || st.skipped) continue;
      const a = [...attempts.values()].find((x) => x.sessionId === s.id && x.itemId === st.item.id && attemptView(x).status === 'scored');
      if (a) {
        st.attempt_id = a.id;
        st.overall = a.result.overall_0_100;
        evidence(st.item, a.result.overall_0_100);
      }
    }
  }

  function sessionNext(s: MockSession): S['SessionNext'] {
    settle(s);
    const elapsed = Math.floor((now() - s.started) / 1000);
    const done = s.steps.filter((x) => x.attempt_id || x.skipped).length;
    const pending = s.steps.find((x) => !x.attempt_id && !x.skipped);
    const base = { session_id: s.id, steps_done: done, target_items: s.target_items, elapsed_s: elapsed };
    if (pending) return { ...base, done: false, choice: choice(pending), item: pending.item };
    if (elapsed >= s.budget_s || done >= s.target_items) return { ...base, done: true, choice: null, item: null };
    const k = s.steps.length;
    if (s.lesson) {
      const next = s.lesson.queue[k];
      if (!next) return { ...base, done: true, choice: null, item: null };
      const label = s.lesson.labels?.[k];
      const step: MockStep = { item: next, label, reason: label?.reason ?? 'focus', served_at: now(), attempt_id: null, overall: null, skipped: false };
      s.steps.push(step);
      return { ...base, done: false, choice: choice(step), item: step.item };
    }
    const step: MockStep = { item: BANK[(k + 1) % BANK.length], reason: SESSION_REASONS[k % SESSION_REASONS.length], served_at: now(), attempt_id: null, overall: null, skipped: false };
    s.steps.push(step);
    return { ...base, done: false, choice: choice(step), item: step.item };
  }

  function endSession(s: MockSession): S['SessionSummary'] {
    if (s.summary) return s.summary;
    settle(s);
    s.status = 'completed';
    s.ended = now();
    const scored = s.steps.filter((x) => x.overall !== null);
    const practiced = [...new Set(scored.map((x) => x.item.primary_skill ?? x.item.skills[0]))];
    s.summary = {
      session_id: s.id,
      kind: s.kind,
      items_completed: scored.length,
      duration_s: Math.min(s.budget_s, Math.floor((s.ended - s.started) / 1000)),
      average_overall_0_100: scored.length ? Math.round(scored.reduce((a, x) => a + (x.overall ?? 0), 0) / scored.length) : null,
      skills_practiced: practiced,
      mastery_changes: practiced.map((id) => ({ skill_id: id, p_before: s.before[id] ?? skill(id).p, p_after: Math.round(skill(id).p * 100) / 100 })),
      lesson: s.lesson
        ? s.lesson.onEnd(
            scored.map((x) => x.overall ?? 0),
            s.lesson.queue.length > 0 && s.steps.length >= s.lesson.queue.length && s.steps.every((x) => x.attempt_id || x.skipped),
          )
        : null,
      streak: streakChange(s.id),
    };
    return s.summary;
  }

  function placementStep(): S['PlacementStep'] {
    const p = placement!;
    if (p.result) return { placement_id: p.id, status: 'done', choice: null, item: null, items_answered: p.answered.length, max_items: 20, result: p.result };
    if (!p.step) p.step = { item: BANK[p.answered.length % BANK.length], reason: 'placement', served_at: now(), attempt_id: null, overall: null, skipped: false };
    return { placement_id: p.id, status: 'in_progress', choice: choice(p.step), item: p.step.item, items_answered: p.answered.length, max_items: 20, result: null };
  }

  /** Streak without and with one session's attempts (SessionSummary.streak). */
  function streakChange(sessionId: string): S['StreakChange'] {
    const after = streak().current_days;
    const before = streak(sessionId).current_days;
    return { before_days: before, after_days: after, increased: after > before };
  }

  function activityDays(excludeSession?: string) {
    const today = day(now());
    const todays = [...attempts.values()].filter((a) => !a.failed && day(a.createdAt) === today && (!excludeSession || a.sessionId !== excludeSession));
    const days = pastDays.filter((d) => d.date !== today);
    if (todays.length) days.push({ date: today, attempts: todays.length, minutes: Math.max(1, Math.round(todays.length * 0.6)) });
    return days;
  }
  function streak(excludeSession?: string): S['Streak'] {
    const days = new Set(activityDays(excludeSession).map((d) => d.date));
    const t = now();
    const practicedToday = days.has(day(t));
    let current = 0;
    for (let i = practicedToday ? 0 : 1; days.has(day(t - i * DAY_MS)); i++) current++;
    return { current_days: current, best_days: Math.max(history().best, current), practiced_today: practicedToday, timezone: 'UTC' };
  }

  function summary(): S['ProgressSummary'] {
    const scored = [...attempts.values()].filter((a) => !a.failed);
    const st = streak();
    const t = now();
    const active = [...sessions.values()].find((s) => s.status === 'active');
    const list = [...skills.values()];
    return {
      attempts_total: scored.length + history().total,
      attempts_last_7_days: scored.length + history().week,
      average_overall_0_100: scored.length ? Math.round(scored.reduce((a, x) => a + x.result.overall_0_100, 0) / scored.length) : 71,
      streak_days: st.current_days,
      focus_skills: placement?.result?.focus_skills ?? [],
      is_stub: false,
      streak: st,
      minutes_last_7_days: activityDays().filter((d) => d.date > day(t - 7 * DAY_MS)).reduce((a, d) => a + d.minutes, 0),
      due_reviews: list.filter((s) => s.p < 0.5).length,
      placement_done: !!placement?.result,
      active_session_id: active?.id ?? null,
      recent_recordings: recentRecordings(scored),
    };
  }

  const newest = (list: MockAttempt[]) => [...list].sort((a, b) => b.scoredAt - a.scoredAt);
  const phonesOf = (a: MockAttempt) => a.result.words.flatMap((w) => w.phones);

  /** Same rule as the server: SNR under 15 dB or at least 20% unjudged phones, over the last 5 takes. */
  function recentRecordings(scored: MockAttempt[]): S['RecentRecordings'] {
    const last = newest(scored).slice(0, 5);
    const noisy = last.filter((a) => {
      const phones = phonesOf(a);
      const unjudged = phones.filter((p) => p.level === 'unjudged').length;
      return a.result.audio_quality.snr_db < 15 || (phones.length > 0 && unjudged / phones.length >= 0.2);
    }).length;
    return { checked: last.length, noisy };
  }

  function recentAttempts(limit: number): S['RecentAttemptList'] {
    const reads = newest([...attempts.values()].filter((a) => !a.failed)).filter((a) => findItem(a.itemId)?.type !== 'prompt');
    return {
      attempts: reads.slice(0, limit).map((a) => {
        const phones = phonesOf(a);
        return {
          attempt_id: a.id,
          item_id: a.itemId,
          text: findItem(a.itemId)?.text ?? '',
          scored_at: iso(a.scoredAt),
          overall_0_100: a.result.overall_0_100,
          sounds_judged: phones.filter((p) => p.level !== 'unjudged').length,
          sounds_close: phones.filter((p) => p.level === 'accented').length,
          sounds_different: phones.filter((p) => p.level === 'wrong').length,
        };
      }),
    };
  }

  function skillList(): S['SkillProgressList'] {
    const t = now();
    const ids = new Set([...(placement?.result?.focus_skills ?? []), ...skills.keys()]);
    return {
      is_stub: false,
      skills: [...ids].map((id) => {
        const s = skills.get(id);
        const known = s && s.history.length > 0;
        return {
          skill_id: id,
          display_name: SKILL_NAMES[id] ?? id,
          p_mastery: known ? Math.round(s.p * 100) / 100 : null,
          uncertainty: known ? Math.round(s.unc * 100) / 100 : null,
          trend: !known ? null : s.attempts >= 2 ? 'improving' : s.p < 0.35 ? 'declining' : 'stable',
          attempts: (s?.attempts ?? 0) + (known ? 9 : 0),
          last_practiced_at: s?.last ? iso(s.last) : known ? iso(t - DAY_MS) : null,
          stability_days: known ? 3.5 : null,
          due_at: known ? iso(s.p < 0.5 ? t - 3_600_000 : t + 3 * DAY_MS) : null,
        };
      }),
    };
  }

  /** Returns true when the request was handled here. CSRF and session checks already ran. */
  async function handle(req: IncomingMessage, res: ServerResponse, authed: boolean): Promise<boolean> {
    const url = new URL(req.url ?? '/', 'http://mock');
    const path = url.pathname;
    const m = req.method ?? 'GET';
    let match: RegExpExecArray | null;

    if (path === '/__mock/clock' && m === 'POST') {
      const body = await readJson(req);
      offsetMs += Number(body.advance_s ?? 0) * 1000;
      res.statusCode = 204;
      res.end();
      return true;
    }

    const phase2 =
      /^\/v1\/(sessions|placement|progress)(\/|$)/.test(path) ||
      path === '/v1/me/recent-attempts' ||
      /^\/v1\/attempts\/[^/]+\/(prosody|coach)$/.test(path) ||
      (path === '/v1/attempts' && m === 'POST' && String(req.headers['content-type'] ?? '').startsWith('multipart/form-data')) ||
      (/^\/v1\/attempts\/[^/]+$/.test(path) && m === 'GET' && attempts.has(path.split('/')[3])) ||
      (/^\/v1\/items\/[^/]+$/.test(path) && m === 'GET' && !!findItem(path.split('/')[3]));
    if (!phase2) return false;
    if (!authed) {
      problem(res, 401, 'unauthenticated', 'Sign in required');
      return true;
    }

    if ((match = /^\/v1\/items\/([^/]+)$/.exec(path))) {
      send(res, 200, findItem(match![1]));
      return true;
    }

    if (path === '/v1/attempts') {
      const body = (await readBody(req)).toString('latin1');
      const itemId = multipartField(body, 'item_id');
      const sessionId = multipartField(body, 'session_id');
      if (!itemId || !body.includes('name="audio"')) {
        problem(res, 400, 'bad_request', 'Missing item_id or audio');
        return true;
      }
      if (sessionId && !sessions.has(sessionId) && placement?.id !== sessionId) {
        problem(res, 404, 'not_found', 'No such session');
        return true;
      }
      const a = createAttempt(itemId, sessionId);
      if (!a) {
        problem(res, 404, 'not_found', 'No such item');
        return true;
      }
      send(res, 202, { attempt_id: a.id, status: 'uploaded', upload: null });
      scheduleWs(a);
      return true;
    }
    if ((match = /^\/v1\/attempts\/([^/]+)(?:\/(prosody|coach))?$/.exec(path))) {
      const a = attempts.get(match[1]);
      const view = a ? attemptView(a) : null;
      if (!match[2]) {
        if (view) send(res, 200, view);
        else problem(res, 404, 'not_found', 'No such attempt');
        return true;
      }
      if (!a || view?.status !== 'scored') {
        problem(res, 404, 'not_found', 'Not available yet');
        return true;
      }
      if (match[2] === 'prosody') send(res, 200, synthProsody(findItem(a.itemId), a.result, a.n));
      else if (a.coach && (now() >= a.coachAt || scenario === 'ws_silent')) send(res, 200, { attempt_id: a.id, text: a.coach, source: 'llm' });
      else problem(res, 404, 'not_found', 'The coach is still writing');
      return true;
    }

    if (path === '/v1/sessions' && m === 'POST') {
      const body = await readJson(req);
      for (const s of sessions.values()) if (s.status === 'active') s.status = 'abandoned';
      const s: MockSession = {
        id: randomUUID(),
        kind: body.kind === 'review' ? 'review' : 'practice',
        status: 'active',
        budget_s: Number(body.time_budget_s ?? 600),
        target_items: 20,
        started: now(),
        ended: null,
        steps: [],
        before: Object.fromEntries([...skills.entries()].map(([k, v]) => [k, Math.round(v.p * 100) / 100])),
        summary: null,
      };
      for (const id of BANK.map((b) => b.primary_skill ?? '')) if (id && !(id in s.before)) s.before[id] = skill(id).p;
      sessions.set(s.id, s);
      send(res, 201, sessionView(s));
      return true;
    }
    if ((match = /^\/v1\/sessions\/([^/]+)(?:\/(next|skip|end))?$/.exec(path))) {
      const s = sessions.get(match[1]);
      if (!s) {
        problem(res, 404, 'not_found', 'No such session');
        return true;
      }
      const action = match[2];
      if (!action) send(res, 200, sessionView(s));
      else if (action === 'end' && m === 'POST') send(res, 200, endSession(s));
      else if (s.status !== 'active') problem(res, 409, 'invalid_state', 'Session is not active');
      else if (action === 'next' && m === 'GET') send(res, 200, sessionNext(s));
      else if (action === 'skip' && m === 'POST') {
        settle(s);
        const pending = s.steps.find((x) => !x.attempt_id && !x.skipped);
        if (pending) pending.skipped = true;
        send(res, 200, sessionNext(s));
      } else problem(res, 400, 'bad_request', 'Unsupported');
      return true;
    }

    if (path === '/v1/placement' && m === 'POST') {
      placement = { id: randomUUID(), answered: [], step: null, result: null };
      send(res, 201, placementStep());
      return true;
    }
    if ((match = /^\/v1\/placement\/([^/]+)(\/answers)?$/.exec(path))) {
      if (!placement || placement.id !== match[1]) {
        problem(res, 404, 'not_found', 'No such placement');
        return true;
      }
      if (!match[2]) {
        send(res, 200, placementStep());
        return true;
      }
      const body = await readJson(req);
      const id = String(body.attempt_id ?? '');
      if (placement.answered.includes(id)) {
        send(res, 200, placementStep());
        return true;
      }
      const a = attempts.get(id);
      if (!a || a.sessionId !== placement.id || a.itemId !== placement.step?.item.id || attemptView(a).status !== 'scored') {
        problem(res, 409, 'invalid_state', 'Attempt is not a scored answer to the current item');
        return true;
      }
      evidence(placement.step.item, a.result.overall_0_100);
      placement.answered.push(id);
      placement.step = null;
      if (placement.answered.length >= PLACEMENT_ITEMS) {
        placement.result = { focus_skills: PLACEMENT_FOCUS, level_estimate: 'B1', items_answered: placement.answered.length, converged: true };
        for (const f of PLACEMENT_FOCUS) skill(f);
      }
      send(res, 200, placementStep());
      return true;
    }

    if (path === '/v1/progress/summary') send(res, 200, summary());
    else if (path === '/v1/progress/skills') send(res, 200, skillList());
    else if (path === '/v1/me/recent-attempts') send(res, 200, recentAttempts(Math.min(10, Math.max(1, Number(url.searchParams.get('limit') ?? 3) || 3))));
    else if (path === '/v1/progress/activity') send(res, 200, { days: activityDays(), streak: streak() });
    else if ((match = /^\/v1\/progress\/skills\/([^/]+)\/history$/.exec(path))) {
      const id = decodeURIComponent(match[1]);
      const s = skills.get(id);
      if (!s) problem(res, 404, 'not_found', 'No such skill');
      else send(res, 200, { skill_id: id, points: s.history.map((h) => ({ date: h.day, p_mastery: Math.round(h.p * 100) / 100, attempts: h.attempts })) });
    } else problem(res, 404, 'not_found', 'Not found');
    return true;
  }

  /** Start a lesson session (used by courses-mock.ts): abandons the active one, serves `binding.queue` in order. */
  function startLessonSession(binding: MockLessonBinding): S['Session'] {
    for (const s of sessions.values()) if (s.status === 'active') s.status = 'abandoned';
    const s: MockSession = {
      id: randomUUID(),
      kind: 'practice',
      status: 'active',
      budget_s: 1800,
      target_items: binding.queue.length,
      started: now(),
      ended: null,
      steps: [],
      before: Object.fromEntries([...skills.entries()].map(([k, v]) => [k, Math.round(v.p * 100) / 100])),
      summary: null,
      lesson: binding,
    };
    for (const it of binding.queue) for (const id of it.skills) if (!(id in s.before)) s.before[id] = skill(id).p;
    sessions.set(s.id, s);
    return sessionView(s);
  }

  return {
    handle,
    reset,
    setScenario: (s: Scenario) => (scenario = s),
    startLessonSession,
    registerItems: (items: Item[]) => {
      for (const it of items) if (!findItem(it.id)) extra.push(it);
    },
  };
}
