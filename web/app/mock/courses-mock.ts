/**
 * Stand-in for the 1.4 courses backend (GET /v1/courses, GET /v1/courses/{id},
 * POST /v1/lessons/{id}/start, GET /v1/me/practice-words), used when MOCK=1.
 *
 * Lessons run as Phase 2 mock sessions (`phase2.startLessonSession`): /next serves the lesson's
 * queue in order and /end returns SessionSummary.lesson and .streak.
 *
 * Two learner profiles: `new` after register (nothing completed, L1-based practice words) and
 * `returning` after login (two R and L lessons and one For you lesson done, practice words with
 * history). POST /__mock/learner {"profile": "new" | "returning"} switches without signing in again.
 *
 * Lesson queues use on-topic items per course (COURSE_ITEMS), each with reference audio served at
 * GET /__mock/course-audio/{item_id}.wav, and every pick names the lesson's sound.
 */
import type { IncomingMessage, ServerResponse } from 'node:http';
import type { components } from '../src/api/schema';
import type { MockLessonBinding, MockLessonLabel } from './phase2-mock.ts';
import { toneWav } from './phase3-mock.ts';

type S = components['schemas'];
type Item = S['Item'];
export type LearnerProfile = 'new' | 'returning';

interface AuthoredCourse {
  id: string;
  key: string;
  skills: string[];
  lessons: { skills: string[]; items: number }[];
}

const lessons = (skills: string[][], items: number[]) => skills.map((s, i) => ({ skills: s, items: items[i] }));
const AUTHORED: AuthoredCourse[] = [
  {
    id: 'r-and-l',
    key: 'r_and_l',
    skills: ['contrast:L-R', 'phone:R@onset', 'phone:L@onset', 'phone:L@coda'],
    lessons: lessons(
      [['contrast:L-R'], ['phone:R@onset'], ['phone:L@onset'], ['contrast:L-R'], ['phone:L@coda', 'phone:R@coda'], ['contrast:L-R']],
      [6, 7, 7, 8, 8, 8],
    ),
  },
  {
    id: 'th-sounds',
    key: 'th_sounds',
    skills: ['phone:TH', 'phone:DH', 'contrast:TH-S', 'contrast:DH-D'],
    lessons: lessons(
      [['phone:TH'], ['phone:DH'], ['contrast:TH-S'], ['contrast:TH-T', 'contrast:TH-F'], ['contrast:DH-D', 'contrast:DH-Z'], ['contrast:TH-S', 'contrast:DH-D']],
      [6, 6, 7, 8, 8, 8],
    ),
  },
  {
    id: 'vowel-length',
    key: 'vowel_length',
    skills: ['contrast:IY-IH', 'contrast:UW-UH', 'phone:IY', 'phone:IH'],
    lessons: lessons(
      [['phone:IY', 'phone:IH'], ['contrast:IY-IH'], ['contrast:IY-IH'], ['contrast:UW-UH'], ['contrast:UW-UH'], ['contrast:IY-IH', 'contrast:UW-UH']],
      [6, 7, 8, 7, 8, 8],
    ),
  },
  {
    id: 'final-consonants',
    key: 'final_consonants',
    skills: ['phone:T@coda', 'phone:D@coda', 'phone:K@coda', 'phone:S@coda', 'phone:Z@coda'],
    lessons: lessons(
      [['phone:T@coda'], ['phone:D@coda'], ['phone:K@coda', 'phone:P@coda'], ['phone:S@coda', 'phone:Z@coda'], ['phone:N@coda', 'phone:V@coda'], ['phone:T@cluster', 'phone:T@coda']],
      [6, 7, 7, 8, 8, 8],
    ),
  },
  {
    id: 'stress-rhythm',
    key: 'stress_rhythm',
    skills: ['stress:lexical', 'rhythm:sentence', 'phone:AH@unstressed'],
    lessons: lessons(
      [['stress:lexical'], ['stress:lexical'], ['phone:AH@unstressed'], ['rhythm:sentence'], ['rhythm:sentence'], ['stress:lexical', 'rhythm:sentence']],
      [6, 7, 7, 8, 8, 8],
    ),
  },
];
/** Learner-facing names of the skills the mock lessons name in `why`. */
const SKILL_LABEL: Record<string, string> = {
  'contrast:L-R': 'R and L',
  'phone:R@onset': 'R at the start of a word',
  'phone:L@onset': 'L at the start of a word',
  'phone:L@coda': 'L at the end of a word',
  'phone:R@coda': 'R at the end of a word',
  'phone:TH': 'the TH in "think"',
  'phone:DH': 'the TH in "this"',
  'contrast:TH-S': 'TH versus S',
  'contrast:TH-T': 'TH versus T',
  'contrast:TH-F': 'TH versus F',
  'contrast:DH-D': 'TH versus D',
  'contrast:DH-Z': 'TH versus Z',
  'phone:IY': 'the long EE',
  'phone:IH': 'the short I',
  'contrast:IY-IH': 'long EE versus short I',
  'contrast:UW-UH': 'long OO versus short OO',
  'phone:T@coda': 'a final T',
  'phone:D@coda': 'a final D',
  'phone:K@coda': 'a final K',
  'phone:P@coda': 'a final P',
  'phone:S@coda': 'a final S',
  'phone:Z@coda': 'a final Z',
  'phone:N@coda': 'a final N',
  'phone:V@coda': 'a final V',
  'phone:T@cluster': 'final consonant clusters',
  'stress:lexical': 'word stress',
  'rhythm:sentence': 'sentence rhythm',
  'phone:AH@unstressed': 'the weak schwa',
};
const label = (skill: string) => SKILL_LABEL[skill] ?? skill;

type Def = [cid: string, type: Item['type'], text: string, words: string, skill: string, contrast?: string];
/** Course items: `words` is "word:PH PH|word2:PH ..."; `contrast` is "A-B[@position]". */
const DEFS: Record<string, Def[]> = {
  'r-and-l': [
    ['pc-right-light', 'perception', 'right', 'right:R AY1 T', 'contrast:L-R', 'R-L@onset'],
    ['mp-right-light', 'minimal_pair', 'right / light', 'right:R AY1 T|light:L AY1 T', 'contrast:L-R', 'R-L@onset'],
    ['mp-rice-lice', 'minimal_pair', 'rice / lice', 'rice:R AY1 S|lice:L AY1 S', 'contrast:L-R', 'R-L@onset'],
    ['mp-road-load', 'minimal_pair', 'road / load', 'road:R OW1 D|load:L OW1 D', 'contrast:L-R', 'R-L@onset'],
    ['mp-red-led', 'minimal_pair', 'red / led', 'red:R EH1 D|led:L EH1 D', 'contrast:L-R', 'R-L@onset'],
    ['mp-grass-glass', 'minimal_pair', 'grass / glass', 'grass:G R AE1 S|glass:G L AE1 S', 'contrast:L-R', 'R-L@cluster'],
    ['w-rain', 'word', 'rain', 'rain:R EY1 N', 'phone:R@onset'],
    ['w-river', 'word', 'river', 'river:R IH1 V ER0', 'phone:R@onset'],
    ['w-lemon', 'word', 'lemon', 'lemon:L EH1 M AH0 N', 'phone:L@onset'],
    ['w-light', 'word', 'light', 'light:L AY1 T', 'phone:L@onset'],
    ['w-ball', 'word', 'ball', 'ball:B AO1 L', 'phone:L@coda'],
    ['w-car', 'word', 'car', 'car:K AA1 R', 'phone:R@coda'],
    ['ph-really-like', 'phrase', 'really like', 'really:R IH1 L IY0|like:L AY1 K', 'contrast:L-R'],
    ['s-red-lorry', 'sentence', 'Red lorry, yellow lorry.', 'red:R EH1 D|lorry:L AA1 R IY0|yellow:Y EH1 L OW0|lorry:L AA1 R IY0', 'contrast:L-R'],
  ],
  'th-sounds': [
    ['pc-thin-sin', 'perception', 'thin', 'thin:TH IH1 N', 'contrast:TH-S', 'TH-S@onset'],
    ['w-think', 'word', 'think', 'think:TH IH1 NG K', 'phone:TH'],
    ['w-three', 'word', 'three', 'three:TH R IY1', 'phone:TH'],
    ['w-bath', 'word', 'bath', 'bath:B AE1 TH', 'phone:TH'],
    ['w-this', 'word', 'this', 'this:DH IH1 S', 'phone:DH'],
    ['w-mother', 'word', 'mother', 'mother:M AH1 DH ER0', 'phone:DH'],
    ['mp-think-sink', 'minimal_pair', 'think / sink', 'think:TH IH1 NG K|sink:S IH1 NG K', 'contrast:TH-S', 'TH-S@onset'],
    ['mp-thick-sick', 'minimal_pair', 'thick / sick', 'thick:TH IH1 K|sick:S IH1 K', 'contrast:TH-S', 'TH-S@onset'],
    ['mp-three-tree', 'minimal_pair', 'three / tree', 'three:TH R IY1|tree:T R IY1', 'contrast:TH-T', 'TH-T@onset'],
    ['mp-free-three', 'minimal_pair', 'free / three', 'free:F R IY1|three:TH R IY1', 'contrast:TH-F', 'TH-F@onset'],
    ['mp-they-day', 'minimal_pair', 'they / day', 'they:DH EY1|day:D EY1', 'contrast:DH-D', 'DH-D@onset'],
    ['ph-thank-you', 'phrase', 'thank you', 'thank:TH AE1 NG K|you:Y UW1', 'phone:TH'],
    ['s-three-things', 'sentence', 'I think three things.', 'I:AY1|think:TH IH1 NG K|three:TH R IY1|things:TH IH1 NG Z', 'phone:TH'],
  ],
  'vowel-length': [
    ['pc-sheep-ship', 'perception', 'sheep', 'sheep:SH IY1 P', 'contrast:IY-IH', 'IY-IH@medial'],
    ['w-sheep', 'word', 'sheep', 'sheep:SH IY1 P', 'phone:IY'],
    ['w-ship', 'word', 'ship', 'ship:SH IH1 P', 'phone:IH'],
    ['w-feet', 'word', 'feet', 'feet:F IY1 T', 'phone:IY'],
    ['w-fit', 'word', 'fit', 'fit:F IH1 T', 'phone:IH'],
    ['mp-ship-sheep', 'minimal_pair', 'ship / sheep', 'ship:SH IH1 P|sheep:SH IY1 P', 'contrast:IY-IH', 'IH-IY@medial'],
    ['mp-sit-seat', 'minimal_pair', 'sit / seat', 'sit:S IH1 T|seat:S IY1 T', 'contrast:IY-IH', 'IH-IY@medial'],
    ['mp-live-leave', 'minimal_pair', 'live / leave', 'live:L IH1 V|leave:L IY1 V', 'contrast:IY-IH', 'IH-IY@medial'],
    ['mp-pull-pool', 'minimal_pair', 'pull / pool', 'pull:P UH1 L|pool:P UW1 L', 'contrast:UW-UH', 'UH-UW@medial'],
    ['mp-full-fool', 'minimal_pair', 'full / fool', 'full:F UH1 L|fool:F UW1 L', 'contrast:UW-UH', 'UH-UW@medial'],
    ['ph-green-tea', 'phrase', 'green tea', 'green:G R IY1 N|tea:T IY1', 'contrast:IY-IH'],
    ['s-sheep-ship', 'sentence', 'The sheep is on the ship.', 'the:DH AH0|sheep:SH IY1 P|is:IH1 Z|on:AA1 N|the:DH AH0|ship:SH IH1 P', 'contrast:IY-IH'],
  ],
  'final-consonants': [
    ['pc-cap-cat', 'perception', 'cap', 'cap:K AE1 P', 'phone:P@coda', 'P-T@coda'],
    ['w-cat', 'word', 'cat', 'cat:K AE1 T', 'phone:T@coda'],
    ['w-bed', 'word', 'bed', 'bed:B EH1 D', 'phone:D@coda'],
    ['w-book', 'word', 'book', 'book:B UH1 K', 'phone:K@coda'],
    ['w-cup', 'word', 'cup', 'cup:K AH1 P', 'phone:P@coda'],
    ['w-bus', 'word', 'bus', 'bus:B AH1 S', 'phone:S@coda'],
    ['w-dogs', 'word', 'dogs', 'dogs:D AO1 G Z', 'phone:Z@coda'],
    ['w-seven', 'word', 'seven', 'seven:S EH1 V AH0 N', 'phone:N@coda'],
    ['mp-bet-bed', 'minimal_pair', 'bet / bed', 'bet:B EH1 T|bed:B EH1 D', 'phone:D@coda', 'T-D@coda'],
    ['mp-back-bag', 'minimal_pair', 'back / bag', 'back:B AE1 K|bag:B AE1 G', 'phone:K@coda', 'K-G@coda'],
    ['ph-hot-cup', 'phrase', 'a hot cup', 'a:AH0|hot:HH AA1 T|cup:K AH1 P', 'phone:T@coda'],
    ['s-last-test', 'sentence', 'I passed the last test.', 'I:AY1|passed:P AE1 S T|the:DH AH0|last:L AE1 S T|test:T EH1 S T', 'phone:T@cluster'],
  ],
  'stress-rhythm': [
    ['w-photograph', 'word', 'photograph', 'photograph:F OW1 T AH0 G R AE2 F', 'stress:lexical'],
    ['w-banana', 'word', 'banana', 'banana:B AH0 N AE1 N AH0', 'stress:lexical'],
    ['w-computer', 'word', 'computer', 'computer:K AH0 M P Y UW1 T ER0', 'stress:lexical'],
    ['w-photography', 'word', 'photography', 'photography:F AH0 T AA1 G R AH0 F IY0', 'stress:lexical'],
    ['w-hotel', 'word', 'hotel', 'hotel:HH OW0 T EH1 L', 'stress:lexical'],
    ['mp-record-record', 'minimal_pair', 'REcord / reCORD', 'record:R EH1 K ER0 D|record:R IH0 K AO1 R D', 'stress:lexical'],
    ['w-about', 'word', 'about', 'about:AH0 B AW1 T', 'phone:AH@unstressed'],
    ['w-sofa', 'word', 'sofa', 'sofa:S OW1 F AH0', 'phone:AH@unstressed'],
    ['ph-cup-of-tea', 'phrase', 'a cup of tea', 'a:AH0|cup:K AH1 P|of:AH0 V|tea:T IY1', 'rhythm:sentence'],
    ['ph-fish-and-chips', 'phrase', 'fish and chips', 'fish:F IH1 SH|and:AH0 N D|chips:CH IH1 P S', 'rhythm:sentence'],
    ['s-go-home', 'sentence', 'I want to go home.', 'I:AY1|want:W AA1 N T|to:T AH0|go:G OW1|home:HH OW1 M', 'rhythm:sentence'],
    ['s-take-photo', 'sentence', 'Can I take a photo?', 'can:K AE1 N|I:AY1|take:T EY1 K|a:AH0|photo:F OW1 T OW0', 'rhythm:sentence'],
  ],
};
const RUNG: Record<Item['type'], number> = { perception: 0, word: 1, minimal_pair: 2, phrase: 3, sentence: 4, prompt: 5 };
const LEVEL: Record<Item['type'], S['CefrLevel']> = { perception: 'A1', word: 'A1', minimal_pair: 'A2', phrase: 'A2', sentence: 'B1', prompt: 'B1' };

let serial = 0;
function courseItem([cid, type, text, words, skill, contrast]: Def): Item {
  serial++;
  const ws = words.split('|').map((w) => {
    const [word, ph] = w.split(':');
    const us = ph.split(' ');
    return { word, us, uk: us };
  });
  const phones = ws.map((w) => w.us.join(' ')).join(type === 'minimal_pair' ? ' / ' : ' ');
  const [pair, position] = (contrast ?? '').split('@');
  const [a, b] = pair ? (pair.split('-') as S['Phoneme'][]) : [];
  const target = skill.startsWith('phone:') ? [skill.slice(6).split('@')[0] as S['Phoneme']] : skill.startsWith('contrast:') ? (skill.slice(9).split('-') as S['Phoneme'][]) : [];
  const id = `c0000000-0000-4000-8000-${serial.toString(16).padStart(12, '0')}`;
  return {
    id,
    content_id: `mock-${cid}`,
    type,
    text,
    phones,
    phones_uk: phones,
    words: ws,
    meta: { target_phonemes: target, contrast: a ? { a, b: b ?? null, position } : null, uk_needs_review: true },
    skills: [skill],
    primary_skill: skill,
    level: LEVEL[type],
    l1_tags: ['zh', 'yue', 'ja', 'ko', 'vi', 'hi'],
    reference_audio: [
      { accent: 'us', voice: 'mock', url: `/__mock/course-audio/${id}.wav`, mime_type: 'audio/wav', duration_ms: 600, expires_at: '2099-01-01T00:00:00Z' },
    ],
  };
}
export const COURSE_ITEMS: Record<string, Item[]> = Object.fromEntries(Object.entries(DEFS).map(([c, ds]) => [c, ds.map(courseItem)]));

/** A lesson queue: items on the lesson's skills first, then the rest of the course, easy to hard. */
function lessonQueue(pool: Item[], skills: string[], count: number, why: (skill: string) => string, offset: number): { queue: Item[]; labels: MockLessonLabel[] } {
  const on = pool.filter((i) => skills.includes(i.primary_skill ?? ''));
  const rest = pool.filter((i) => !on.includes(i));
  const rot = (xs: Item[]) => xs.map((_, k) => xs[(k + offset) % xs.length]);
  const queue = [...rot(on), ...rot(rest)].slice(0, Math.min(count, pool.length));
  queue.sort((x, y) => RUNG[x.type] - RUNG[y.type]);
  const labels = queue.map((it): MockLessonLabel => {
    const skill = skills.includes(it.primary_skill ?? '') ? it.primary_skill! : skills[0];
    return { skill, reason: 'focus', why: why(skill) };
  });
  return { queue, labels };
}

const FOR_YOU_ROUND = 5;
const FOR_YOU_ITEMS = 8;
const FOR_YOU_SKILLS: Record<LearnerProfile, string[]> = {
  new: ['contrast:L-R', 'phone:TH'],
  returning: ['contrast:L-R', 'contrast:IY-IH'],
};

interface Progress {
  status: 'in_progress' | 'completed';
  best: number | null;
  completedAt: string | null;
  /** Latest start or finish (CourseSummary.last_activity_at). */
  at: string;
}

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
function readJson(req: IncomingMessage): Promise<Record<string, unknown>> {
  return new Promise((resolve) => {
    let b = '';
    req.on('data', (c: Buffer) => (b += String(c)));
    req.on('end', () => {
      try {
        resolve(JSON.parse(b || '{}') as Record<string, unknown>);
      } catch {
        resolve({});
      }
    });
  });
}
const round2 = (x: number) => Math.round(x * 1000) / 1000;

export function createCoursesMock(phase2: { startLessonSession: (b: MockLessonBinding) => S['Session']; registerItems: (items: Item[]) => void; reset: (profile: 'new' | 'returning') => void }) {
  phase2.registerItems(Object.values(COURSE_ITEMS).flat());
  let profile: LearnerProfile = 'new';
  let progress = new Map<string, Progress>();
  let forYouDone = 0;

  function reset(p: LearnerProfile = 'new') {
    profile = p;
    progress = new Map();
    forYouDone = 0;
    if (p === 'returning') {
      const t = Date.now();
      const ago = (h: number) => new Date(t - h * 3_600_000).toISOString();
      // Most recent activity is in R and L (2 of 6 done), while For you is recommended.
      progress.set('r-and-l-1', { status: 'completed', best: 82, completedAt: ago(72), at: ago(72) });
      progress.set('r-and-l-2', { status: 'completed', best: 71, completedAt: ago(2), at: ago(2) });
      progress.set('th-sounds-1', { status: 'in_progress', best: null, completedAt: null, at: ago(96) });
      progress.set('for-you-1', { status: 'completed', best: 76, completedAt: ago(26), at: ago(26) });
      forYouDone = 1;
    }
  }
  reset();

  function lessonView(c: AuthoredCourse, i: number): S['Lesson'] {
    const id = `${c.id}-${i + 1}`;
    const pr = progress.get(id);
    const prevDone = i === 0 || progress.get(`${c.id}-${i}`)?.status === 'completed';
    const status: S['LessonStatus'] = pr?.status === 'completed' ? 'completed' : pr ? 'in_progress' : prevDone ? 'available' : 'locked';
    return {
      id,
      course_id: c.id,
      title_key: `course.${c.key}.l${i + 1}.title`,
      order: i + 1,
      item_count: c.lessons[i].items + (c.lessons[i].items >= 8 ? 3 : 2),
      estimated_minutes: 5,
      skills: c.lessons[i].skills,
      status,
      best_score_0_100: pr?.best ?? null,
      completed_at: pr?.completedAt ?? null,
    };
  }

  function forYouLessons(): S['Lesson'][] {
    const start = Math.floor(forYouDone / FOR_YOU_ROUND) * FOR_YOU_ROUND;
    return Array.from({ length: FOR_YOU_ROUND }, (_, k) => {
      const n = start + k + 1;
      const id = `for-you-${n}`;
      const pr = progress.get(id);
      const status: S['LessonStatus'] = n <= forYouDone ? 'completed' : n === forYouDone + 1 ? (pr ? 'in_progress' : 'available') : 'locked';
      return {
        id,
        course_id: 'for-you',
        title_key: 'course.for_you.lesson.title',
        order: k + 1,
        item_count: FOR_YOU_ITEMS,
        estimated_minutes: 5,
        skills: FOR_YOU_SKILLS[profile],
        status,
        best_score_0_100: pr?.best ?? null,
        completed_at: pr?.completedAt ?? null,
      };
    });
  }

  function summaryOf(id: string, kind: S['CourseKind'], key: string, skills: string[], ls: S['Lesson'][]): S['CourseSummary'] {
    const done = ls.filter((l) => l.status === 'completed').length;
    const next = ls.find((l) => l.status === 'in_progress') ?? ls.find((l) => l.status === 'available');
    const mine = [...progress.entries()].filter(([k]) => k.startsWith(`${id}-`) && /^\d+$/.test(k.slice(id.length + 1)));
    const last = mine.map(([, p]) => p.at).sort().at(-1) ?? null;
    const status: S['CourseStatus'] = !mine.length ? 'not_started' : kind === 'authored' && done === ls.length ? 'completed' : 'in_progress';
    return {
      id,
      title_key: `course.${key}.title`,
      description_key: `course.${key}.description`,
      kind,
      skills,
      lesson_count: ls.length,
      lessons_completed: done,
      next_lesson_id: next?.id ?? null,
      progress_0_1: ls.length ? round2(done / ls.length) : 0,
      locked: false,
      recommended: false,
      estimated_minutes: ls.reduce((a, l) => a + l.estimated_minutes, 0),
      status,
      last_activity_at: last,
    };
  }

  function details(): S['CourseDetail'][] {
    const out: S['CourseDetail'][] = AUTHORED.map((c) => {
      const ls = c.lessons.map((_, i) => lessonView(c, i));
      return { ...summaryOf(c.id, 'authored', c.key, c.skills, ls), lessons: ls };
    });
    const fy = forYouLessons();
    out.push({ ...summaryOf('for-you', 'generated', 'for_you', FOR_YOU_SKILLS[profile], fy), lessons: fy });
    // New learner: the course matching the (mock) L1 focus; returning learner: For you.
    const rec = profile === 'returning' ? 'for-you' : 'r-and-l';
    for (const c of out) c.recommended = c.id === rec;
    return out;
  }

  function progressOf(courseId: string): number {
    return details().find((c) => c.id === courseId)?.progress_0_1 ?? 0;
  }

  function queueFor(lesson: S['Lesson'], course: S['CourseDetail']) {
    if (course.id === 'for-you') {
      const pool = Object.values(COURSE_ITEMS)
        .flat()
        .filter((i) => lesson.skills.includes(i.primary_skill ?? ''));
      return lessonQueue(pool, lesson.skills, lesson.item_count, (s) => `For you: ${label(s)}, one of your weakest sounds.`, lesson.order);
    }
    return lessonQueue(COURSE_ITEMS[course.id] ?? [], lesson.skills, lesson.item_count, (s) => `Lesson focus: ${label(s)}.`, lesson.order - 1);
  }

  function start(lesson: S['Lesson'], course: S['CourseDetail']): S['Session'] {
    const startedAt = new Date().toISOString();
    const existing = progress.get(lesson.id);
    if (existing) existing.at = startedAt;
    else progress.set(lesson.id, { status: 'in_progress', best: null, completedAt: null, at: startedAt });
    const { queue, labels } = queueFor(lesson, course);
    return phase2.startLessonSession({
      ref: { lesson_id: lesson.id, course_id: course.id, index: lesson.order, lesson_count: course.lesson_count, item_count: queue.length },
      queue,
      labels,
      focus: lesson.skills,
      onEnd: (scores, allAnswered) => {
        const before = progressOf(course.id);
        const wasDone = details().find((c) => c.id === course.id)?.status === 'completed';
        const completed = allAnswered && scores.length > 0;
        const score = scores.length ? Math.round(scores.reduce((a, x) => a + x, 0) / scores.length) : null;
        const pr = progress.get(lesson.id) ?? { status: 'in_progress', best: null, completedAt: null, at: '' };
        pr.at = new Date().toISOString();
        progress.set(lesson.id, pr);
        if (score !== null) pr.best = Math.max(pr.best ?? 0, score);
        let after = before;
        if (completed) {
          if (pr.status !== 'completed') {
            pr.completedAt = new Date().toISOString();
            if (course.id === 'for-you') forYouDone++;
          }
          pr.status = 'completed';
          progress.set(lesson.id, pr);
          // For you: report the end of a round as 1.0 before the next round starts at 0.
          after = course.id === 'for-you' && forYouDone % FOR_YOU_ROUND === 0 ? 1 : progressOf(course.id);
        }
        const all = details();
        const next = all.find((c) => c.id === course.id)?.next_lesson_id ?? null;
        // The course just finished: suggest the next authored course not completed, in order.
        let nextCourse: string | null = null;
        const nowDone = all.find((c) => c.id === course.id)?.status === 'completed';
        if (course.kind === 'authored' && nowDone && !wasDone) {
          const order = AUTHORED.map((c) => c.id);
          const i = order.indexOf(course.id);
          const rotated = [...order.slice(i + 1), ...order.slice(0, i)];
          nextCourse = rotated.find((id) => all.find((c) => c.id === id)?.status !== 'completed') ?? null;
        }
        return {
          lesson_id: lesson.id,
          course_id: course.id,
          completed,
          score_0_100: score,
          course_progress_before_0_1: before,
          course_progress_after_0_1: after,
          next_lesson_id: next,
          next_course_id: nextCourse,
        };
      },
    });
  }

  function practiceWords(limit: number): S['PracticeWordList'] {
    const t = Date.now();
    const words = Object.values(COURSE_ITEMS)
      .map((items) => items.filter((b) => b.type === 'word' || b.type === 'minimal_pair').slice(0, 3))
      .flat()
      .map((b, i): S['PracticeWord'] => {
      const seen = profile === 'returning' && i % 2 === 0;
      const phones = (b.meta.target_phonemes ?? []).slice(0, 2);
      return {
        word: b.text,
        item_id: b.id,
        content_id: b.content_id,
        kind: b.type,
        weakness_0_1: round2(Math.max(0.05, seen ? 0.78 - i * 0.04 : 0.46 - i * 0.02)),
        reason: seen ? (i === 0 ? 'recent_misses' : 'not_practiced_lately') : 'new_word',
        reasons: seen ? [i === 0 ? 'recent_misses' : 'not_practiced_lately', 'weak_phones', 'l1_pattern'] : ['new_word', 'l1_pattern'],
        last_practiced_at: seen ? new Date(t - (i + 1) * 86_400_000).toISOString() : null,
        weak_phones: phones,
        attempts: seen ? 3 + i : 0,
      };
    });
    words.sort((a, b) => b.weakness_0_1 - a.weakness_0_1 || a.content_id.localeCompare(b.content_id));
    return { words: words.slice(0, limit) };
  }

  /** Returns true when the request was handled here. CSRF and session checks already ran. */
  async function handle(req: IncomingMessage, res: ServerResponse, authed: boolean): Promise<boolean> {
    const url = new URL(req.url ?? '/', 'http://mock');
    const path = url.pathname;
    const m = req.method ?? 'GET';
    let match: RegExpExecArray | null;

    if ((match = /^\/__mock\/course-audio\/([^/]+)\.wav$/.exec(path))) {
      const idx = Object.values(COURSE_ITEMS).flat().findIndex((i) => i.id === match![1]);
      if (idx < 0) problem(res, 404, 'not_found', 'No such audio');
      else {
        res.statusCode = 200;
        res.setHeader('Content-Type', 'audio/wav');
        res.end(toneWav(600, 260 + (idx % 12) * 25));
      }
      return true;
    }
    if (path === '/__mock/learner' && m === 'POST') {
      const body = await readJson(req);
      const profile = body.profile === 'returning' ? 'returning' : 'new';
      reset(profile);
      phase2.reset(profile);
      res.statusCode = 204;
      res.end();
      return true;
    }
    const mine = /^\/v1\/(courses(\/[^/]+)?|lessons\/[^/]+\/start|me\/practice-words)$/.test(path);
    if (!mine) return false;
    if (!authed) {
      problem(res, 401, 'unauthenticated', 'Sign in required');
      return true;
    }
    if (path === '/v1/courses' && m === 'GET') {
      send(res, 200, { courses: details().map(({ lessons: _l, ...c }) => c) });
      return true;
    }
    if ((match = /^\/v1\/courses\/([^/]+)$/.exec(path)) && m === 'GET') {
      const c = details().find((x) => x.id === match![1]);
      if (c) send(res, 200, c);
      else problem(res, 404, 'not_found', 'No such course');
      return true;
    }
    if ((match = /^\/v1\/lessons\/([^/]+)\/start$/.exec(path)) && m === 'POST') {
      const id = match[1];
      const course = details().find((c) => c.lessons.some((l) => l.id === id));
      const lesson = course?.lessons.find((l) => l.id === id);
      if (!course || !lesson) problem(res, 404, 'not_found', 'No such lesson');
      else if (lesson.status === 'locked') problem(res, 409, 'invalid_state', 'This lesson is locked', 'Finish the previous lesson first.');
      else send(res, 201, start(lesson, course));
      return true;
    }
    if (path === '/v1/me/practice-words' && m === 'GET') {
      const limit = Number(url.searchParams.get('limit') ?? 10);
      if (!Number.isInteger(limit) || limit < 1 || limit > 50) problem(res, 400, 'bad_request', 'Bad limit');
      else send(res, 200, practiceWords(limit));
      return true;
    }
    problem(res, 405, 'bad_request', 'Unsupported method');
    return true;
  }

  return { handle, reset };
}
