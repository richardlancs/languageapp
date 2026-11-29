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
 */
import type { IncomingMessage, ServerResponse } from 'node:http';
import type { components } from '../src/api/schema';
import { BANK, type MockLessonBinding } from './phase2-mock.ts';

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
const FOR_YOU_ROUND = 5;
const FOR_YOU_ITEMS = 8;
const FOR_YOU_SKILLS: Record<LearnerProfile, string[]> = {
  new: ['contrast:L-R', 'phone:TH'],
  returning: ['contrast:L-R', 'phone:V'],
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

export function createCoursesMock(phase2: { startLessonSession: (b: MockLessonBinding) => S['Session'] }) {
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

  function queueFor(lessonId: string, count: number): Item[] {
    const seed = [...lessonId].reduce((a, ch) => a + ch.charCodeAt(0), 0);
    return Array.from({ length: count }, (_, k) => BANK[(seed + k) % BANK.length]);
  }

  function start(lesson: S['Lesson'], course: S['CourseDetail']): S['Session'] {
    const startedAt = new Date().toISOString();
    const existing = progress.get(lesson.id);
    if (existing) existing.at = startedAt;
    else progress.set(lesson.id, { status: 'in_progress', best: null, completedAt: null, at: startedAt });
    const queue = queueFor(lesson.id, lesson.item_count);
    return phase2.startLessonSession({
      ref: { lesson_id: lesson.id, course_id: course.id, index: lesson.order, lesson_count: course.lesson_count, item_count: queue.length },
      queue,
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
    const words = BANK.filter((b) => b.type === 'word' || b.type === 'minimal_pair').map((b, i): S['PracticeWord'] => {
      const seen = profile === 'returning' && i % 2 === 0;
      const phones = (b.meta.target_phonemes ?? []).slice(0, 2);
      return {
        word: b.text,
        item_id: b.id,
        content_id: b.content_id,
        kind: b.type,
        weakness_0_1: round2(seen ? 0.78 - i * 0.07 : 0.46 - i * 0.04),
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

    if (path === '/__mock/learner' && m === 'POST') {
      const body = await readJson(req);
      reset(body.profile === 'returning' ? 'returning' : 'new');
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
