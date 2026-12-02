/**
 * Stateful stand-in for the Phase 3 backend, used by the Vite mock plugin when MOCK=1:
 * free-speech prompt items, streamed audio over /v1/ws (stream.ack, stream.partial,
 * free_speech.result), conversations (turns with partner TTS audio as a generated WAV, recasts,
 * conversation.status), weekly reports and goals, plans/entitlements/checkout/portal (no real
 * payment: checkout and portal are local pages that flip the plan and redirect back), and DSAR
 * export/delete jobs. One learner per dev server; state resets on register/login.
 */
import { randomUUID } from 'node:crypto';
import type { IncomingMessage, ServerResponse } from 'node:http';
import type { components } from '../src/api/schema';

type S = components['schemas'];
type Send = (frame: unknown) => void;

const iso = (ms = Date.now()) => new Date(ms).toISOString();
const MOCK_PASSWORD = 'correct-horse-battery-staple';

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
async function readJson(req: IncomingMessage): Promise<Record<string, unknown>> {
  const chunks: Buffer[] = [];
  for await (const c of req) chunks.push(c as Buffer);
  try {
    return JSON.parse(Buffer.concat(chunks).toString() || '{}') as Record<string, unknown>;
  } catch {
    return {};
  }
}

function prompt(id: string, content_id: string, text: string, extra: Record<string, unknown>): S['Item'] {
  return {
    id,
    content_id,
    type: 'prompt',
    text,
    phones: '',
    phones_uk: '',
    words: [],
    meta: { target_phonemes: [], contrast: null, uk_needs_review: false, ...extra } as S['ItemMeta'],
    skills: [],
    primary_skill: null,
    level: 'B1',
    l1_tags: ['zh', 'yue', 'ja', 'ko', 'vi', 'hi'],
    reference_audio: [],
  };
}

const PICTURE_SVG = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 200"><rect width="320" height="200" fill="#D0F4E0"/><rect x="20" y="120" width="280" height="12" fill="#775801"/><circle cx="90" cy="80" r="26" fill="#2F3BD6"/><rect x="70" y="106" width="40" height="40" fill="#2F3BD6"/><circle cx="230" cy="80" r="26" fill="#047C54"/><rect x="210" y="106" width="40" height="40" fill="#047C54"/><rect x="140" y="96" width="40" height="24" fill="#FFFFFF" stroke="#12142B"/></svg>`;

export const PROMPTS: S['Item'][] = [
  prompt('c3000000-0000-4000-8000-000000000001', 'pd-cafe-0001', 'Describe what is happening in this picture.', {
    task: 'picture_description',
    image_url: '/__mock/picture.svg',
    image_alt: 'Two people sitting at a cafe table with a laptop between them.',
  }),
  prompt('c3000000-0000-4000-8000-000000000002', 'iq-project-0001', 'Tell me about a project you are proud of.', { task: 'interview_answer' }),
];

const SCENARIOS: S['Scenario'][] = [
  {
    id: 'interview-software-01',
    kind: 'job_interview',
    title: 'Software job interview',
    description: 'A first-round interview for a software developer role.',
    level: 'B1',
    partner_role: 'Hiring manager',
    learner_role: 'Candidate',
    goal: 'Describe a recent project and your role in it.',
    opening_line: 'Thanks for coming in. Could you tell me a little about yourself?',
    target_words: ['really', 'role', 'project', 'three'],
    target_skills: ['contrast:L-R', 'phone:TH'],
    max_learner_turns: 3,
    l1_tags: ['ja', 'ko'],
  },
  {
    id: 'cafe-order-01',
    kind: 'ordering_food',
    title: 'Ordering at a cafe',
    description: 'Order a drink and a snack, and ask a question about the menu.',
    level: 'A2',
    partner_role: 'Barista',
    learner_role: 'Customer',
    goal: 'Order a drink and something to eat.',
    opening_line: 'Hi there! What can I get for you today?',
    target_words: ['latte', 'three', 'please'],
    target_skills: ['phone:TH'],
    max_learner_turns: 5,
    l1_tags: ['zh', 'vi'],
  },
];

const LEARNER_SCRIPT = ['I really like working with my team', 'I was the lead developer on a three month project', 'I think my role was to help everyone'];
const PARTNER_SCRIPT = [
  { text: 'I see, really interesting. What was your role in the project?', recasts: [{ word: 'really', skill_id: 'contrast:L-R' }] },
  { text: 'A three month project, great. What was the hardest part?', recasts: [{ word: 'three', skill_id: 'phone:TH' }] },
  { text: 'Thank you, that was a clear answer about your role. We will be in touch.', recasts: [{ word: 'role', skill_id: 'contrast:L-R' }] },
];

/** A short 24 kHz mono 16-bit WAV tone (stands in for Kokoro TTS). */
export function toneWav(ms = 600, hz = 330): Buffer {
  const rate = 24_000;
  const n = Math.round((rate * ms) / 1000);
  const buf = Buffer.alloc(44 + n * 2);
  buf.write('RIFF', 0);
  buf.writeUInt32LE(36 + n * 2, 4);
  buf.write('WAVEfmt ', 8);
  buf.writeUInt32LE(16, 16);
  buf.writeUInt16LE(1, 20);
  buf.writeUInt16LE(1, 22);
  buf.writeUInt32LE(rate, 24);
  buf.writeUInt32LE(rate * 2, 28);
  buf.writeUInt16LE(2, 32);
  buf.writeUInt16LE(16, 34);
  buf.write('data', 36);
  buf.writeUInt32LE(n * 2, 40);
  for (let i = 0; i < n; i++) buf.writeInt16LE(Math.round(Math.sin((2 * Math.PI * hz * i) / rate) * 6000 * Math.min(1, (n - i) / 2000)), 44 + i * 2);
  return buf;
}

/** Free-speech result over the first `count` words of `text`; every 4th word is "not sure". */
export function freeResult(attemptId: string, task: S['FreeSpeechTask'], text: string, count: number, partial: boolean): S['FreeSpeechResult'] {
  const all = text.split(/\s+/).filter(Boolean);
  const ws = all.slice(0, Math.max(0, Math.min(all.length, count)));
  const words: S['FreeSpeechWord'][] = [];
  const regions: S['LowConfidenceRegion'][] = [];
  let t = 200;
  ws.forEach((w, i) => {
    const start = t;
    const end = t + 280;
    t = end + 60;
    const word = w.toLowerCase();
    if (i % 4 === 1) {
      words.push({ text: word, start_ms: start, end_ms: end, asr_confidence: 0.42, score: null });
      regions.push({ start_ms: start, end_ms: end, word_start: i, word_end: i + 1, reason: 'asr_confidence' });
    } else {
      const score = i % 4 === 2 ? 52 : 88;
      words.push({
        text: word,
        start_ms: start,
        end_ms: end,
        asr_confidence: 0.93,
        score: { text: word, start_ms: start, end_ms: end, score_0_100: score, stress: null, phones: [] },
      });
    }
  });
  const scored = words.filter((w) => w.score).length;
  const reliable = !partial && scored >= 3;
  return {
    attempt_id: attemptId,
    model_version: 'freespeech-v0.1.0-mock',
    asr_model_version: 'fake-asr',
    task,
    audio_quality: { snr_db: 22, clipped: false, too_short: false },
    duration_ms: t,
    transcript: words.map((w) => w.text).join(' '),
    words,
    low_confidence_regions: regions,
    prosody: null,
    fluency: { speech_rate_wpm: 112, articulation_rate_sps: 3.9, pause_count: 2, long_pause_count: 0, mean_pause_ms: 420, filled_pause_count: 0 },
    scored_word_ratio: words.length ? scored / words.length : 0,
    overall_0_100: reliable ? 76 : null,
    intelligibility: reliable ? { score_0_100: 71, ci_low_0_100: 62, ci_high_0_100: 80, model_version: 'intel-v0.1.0-so762', calibration: 'so762_proxy', reliable: true } : null,
    is_partial: partial,
  };
}

interface MockConversation {
  conv: S['Conversation'];
  learnerTurns: number;
}
interface MockStream {
  id: string;
  attemptId: string;
  task: S['FreeSpeechTask'];
  itemId: string | null;
  conversationId: string | null;
  frames: number;
  lastAck: number;
  ended: boolean;
}

export function createPhase3Mock() {
  let conversations = new Map<string, MockConversation>();
  let freeResults = new Map<string, S['FreeSpeechResult']>();
  let goal: S['WeeklyGoal'] | null = null;
  let plan: S['PlanId'] = 'free';
  let subscription: S['Subscription'] | null = null;
  let jobs: S['DsarJob'][] = [];

  function reset() {
    conversations = new Map();
    freeResults = new Map();
    goal = { kind: 'practice_minutes', skill_id: null, target: 60, progress: 42, met: false };
    plan = 'free';
    subscription = null;
    jobs = [];
  }
  reset();

  const ENT_FREE: S['Entitlements'] = { daily_attempts: 30, daily_free_speech_s: 180, daily_conversation_turns: 10, llm_coach: true, weekly_report: true };
  const ENT_PLUS: S['Entitlements'] = { daily_attempts: null, daily_free_speech_s: 3600, daily_conversation_turns: 200, llm_coach: true, weekly_report: true };
  const PLANS: S['Plan'][] = [
    { id: 'free', name: 'Free', entitlements: ENT_FREE, prices: [] },
    {
      id: 'plus',
      name: 'Plus',
      entitlements: ENT_PLUS,
      prices: [
        { region: 'default', currency: 'usd', amount_minor: 999, interval: 'month' },
        { region: 'default', currency: 'usd', amount_minor: 7999, interval: 'year' },
        { region: 'JP', currency: 'jpy', amount_minor: 1200, interval: 'month' },
        { region: 'JP', currency: 'jpy', amount_minor: 9800, interval: 'year' },
      ],
    },
  ];

  function report(week: string, startDaysAgo: number): S['WeeklyReport'] {
    return {
      week,
      week_start: iso(Date.now() - startDaysAgo * 86_400_000),
      practice_minutes: 42,
      attempts: 61,
      sessions: 5,
      conversations: 1,
      active_days: 4,
      streak_days: 9,
      improved: [{ skill_id: 'phone:TH', p_start: 0.4, p_end: 0.55, attempts: 12 }],
      focus_next: ['contrast:L-R', 'phone:V'],
      intelligibility: [{ day: iso().slice(0, 10), score_0_100: 68, answers: 3, last_at: iso() }],
      intelligibility_change: 3,
      goal: { kind: 'practice_minutes', skill_id: null, target: 60, progress: 42, met: false },
      next_goal: { kind: 'practice_minutes', skill_id: null, target: 60, progress: 0, met: false },
      narrative: 'You practiced 42 minutes on 4 days. Your TH sound rose to 55%. Next week, focus on L and R.',
      narrative_source: 'template',
      generated_at: iso(),
    };
  }

  // ----- WebSocket streaming -----
  const streams = new Map<string, MockStream>();
  let current: MockStream | null = null;
  const env = (type: string, payload: unknown) => ({ type, id: randomUUID(), ts: iso(), payload });

  function scriptFor(s: MockStream): string {
    if (s.conversationId) {
      const c = conversations.get(s.conversationId);
      return LEARNER_SCRIPT[Math.min(LEARNER_SCRIPT.length - 1, c?.learnerTurns ?? 0)];
    }
    return 'In the picture two people are sitting at a cafe and they really seem to enjoy working together on a laptop';
  }

  function ack(s: MockStream, out: Send) {
    out(env('stream.ack', { stream_id: s.id, attempt_id: s.attemptId, received_seq: s.frames ? s.frames - 1 : null, received_ms: s.frames * 250, max_duration_ms: 90_000 }));
  }

  function finish(s: MockStream, out: Send) {
    const text = scriptFor(s);
    const result = freeResult(s.attemptId, s.task, text, 99, false);
    freeResults.set(s.attemptId, result);
    setTimeout(() => {
      out(env('free_speech.result', { attempt_id: s.attemptId, stream_id: s.id, result, feedback: [{ skill_id: 'contrast:L-R', word_index: 2, phone_index: null, severity: 'minor', message: 'Start the R in "really" with rounded lips, without touching the roof of your mouth.' }] }));
      if (s.conversationId) partnerReply(s, result, out);
    }, 300);
  }

  function partnerReply(s: MockStream, result: S['FreeSpeechResult'], out: Send) {
    const mc = conversations.get(s.conversationId!);
    if (!mc) return;
    const c = mc.conv;
    const learner = c.turns.find((x) => x.attempt_id === s.attemptId);
    if (learner) {
      learner.text = result.transcript;
      out(env('conversation.turn', { conversation_id: c.id, turn: learner }));
    }
    c.status = 'partner_turn';
    out(env('conversation.status', { conversation_id: c.id, status: 'partner_turn' }));
    const line = PARTNER_SCRIPT[Math.min(PARTNER_SCRIPT.length - 1, mc.learnerTurns - 1)];
    const turn: S['ConversationTurn'] = { index: c.turns.length, role: 'partner', text: line.text, attempt_id: null, audio_url: null, recasts: line.recasts, latency_ms: null, created_at: iso() };
    c.turns.push(turn);
    setTimeout(() => out(env('conversation.turn', { conversation_id: c.id, turn })), 300);
    setTimeout(() => {
      turn.audio_url = `/v1/conversations/${c.id}/turns/${turn.index}/audio`;
      turn.latency_ms = 900;
      out(env('conversation.turn', { conversation_id: c.id, turn }));
      c.status = 'active';
      out(env('conversation.status', { conversation_id: c.id, status: 'active' }));
    }, 600);
  }

  /** Text frame from the client. Returns true when handled. */
  function onWsText(msg: { type?: string; id?: string; payload?: Record<string, unknown> }, out: Send): boolean {
    const p = msg.payload ?? {};
    if (msg.type === 'stream.start') {
      const conversationId = (p.conversation_id as string | null) ?? null;
      if (conversationId && !conversations.has(conversationId)) {
        out(env('error', { code: 'not_found', detail: 'No such conversation.', in_reply_to: msg.id ?? null }));
        return true;
      }
      const s: MockStream = {
        id: String(p.stream_id),
        attemptId: (p.attempt_id as string | null) ?? randomUUID(),
        task: (p.task as S['FreeSpeechTask']) ?? 'open_question',
        itemId: (p.item_id as string | null) ?? null,
        conversationId,
        frames: 0,
        lastAck: Date.now(),
        ended: false,
      };
      streams.set(s.id, s);
      current = s;
      ack(s, out);
      return true;
    }
    if (msg.type === 'stream.end' || msg.type === 'stream.cancel') {
      const s = streams.get(String(p.stream_id));
      if (s && !s.ended) {
        s.ended = true;
        if (current === s) current = null;
        if (msg.type === 'stream.end') {
          ack(s, out);
          finish(s, out);
        }
      }
      return true;
    }
    return false;
  }

  /** Binary audio frame (u32 BE seq + bytes) for the connection's open stream. */
  function onWsBinary(data: Buffer, out: Send) {
    const s = current;
    if (!s || s.ended || data.length < 4) return;
    s.frames++;
    if (Date.now() - s.lastAck > 400 || s.frames % 3 === 0) {
      s.lastAck = Date.now();
      ack(s, out);
    }
    if (s.frames % 2 === 0) {
      const words = Math.floor(s.frames / 2);
      out(env('stream.partial', { stream_id: s.id, result: freeResult(s.attemptId, s.task, scriptFor(s), words, true) }));
    }
  }

  // ----- REST -----
  async function handle(req: IncomingMessage, res: ServerResponse, authed: boolean): Promise<boolean> {
    const url = new URL(req.url ?? '/', 'http://mock');
    const path = url.pathname;
    const m = req.method ?? 'GET';
    let match: RegExpExecArray | null;

    if (path === '/__mock/picture.svg') {
      res.setHeader('Content-Type', 'image/svg+xml');
      res.end(PICTURE_SVG);
      return true;
    }
    if (path === '/__mock/checkout') {
      plan = 'plus';
      subscription = { plan_id: 'plus', status: 'active', interval: url.searchParams.get('interval') === 'year' ? 'year' : 'month', current_period_end: iso(Date.now() + 30 * 86_400_000), cancel_at_period_end: false };
      res.statusCode = 302;
      res.setHeader('Location', '/pricing?checkout=success');
      res.end();
      return true;
    }
    if (path === '/__mock/portal') {
      res.statusCode = 302;
      res.setHeader('Location', '/account/billing');
      res.end();
      return true;
    }
    if (path === '/__mock/export.zip') {
      res.setHeader('Content-Type', 'application/zip');
      res.end(Buffer.from('PK\x05\x06' + '\0'.repeat(18), 'latin1'));
      return true;
    }
    if (path === '/v1/plans' && m === 'GET') {
      send(res, 200, { plans: PLANS });
      return true;
    }

    const mine =
      (path === '/v1/items' && m === 'GET' && url.searchParams.get('type') === 'prompt') ||
      (/^\/v1\/items\/[^/]+$/.test(path) && PROMPTS.some((p) => p.id === path.split('/')[3])) ||
      /^\/v1\/(scenarios|conversations|reports|goals|billing|me\/dsar)(\/|$)/.test(path) ||
      /^\/v1\/attempts\/[^/]+\/free-speech$/.test(path) ||
      path === '/v1/progress/intelligibility';
    if (!mine) return false;
    if (!authed) {
      problem(res, 401, 'unauthenticated', 'Sign in required');
      return true;
    }

    if (path === '/v1/items') {
      send(res, 200, { items: PROMPTS, next_cursor: null });
      return true;
    }
    if ((match = /^\/v1\/items\/([^/]+)$/.exec(path))) {
      send(res, 200, PROMPTS.find((p) => p.id === match![1]));
      return true;
    }
    if ((match = /^\/v1\/attempts\/([^/]+)\/free-speech$/.exec(path))) {
      const r = freeResults.get(match[1]);
      if (r) send(res, 200, r);
      else problem(res, 404, 'not_found', 'Not scored yet');
      return true;
    }
    if (path === '/v1/progress/intelligibility') {
      send(res, 200, { calibration: 'so762_proxy', model_version: 'intel-v0.1.0-so762', points: [{ day: iso().slice(0, 10), score_0_100: 71, answers: 2, last_at: iso() }] });
      return true;
    }

    // Conversations
    if (path === '/v1/scenarios') {
      send(res, 200, { scenarios: SCENARIOS });
      return true;
    }
    if (path === '/v1/conversations' && m === 'POST') {
      const body = await readJson(req);
      const sc = SCENARIOS.find((s) => s.id === body.scenario_id);
      if (!sc) {
        problem(res, 404, 'not_found', 'No such scenario');
        return true;
      }
      for (const c of conversations.values()) if (c.conv.status === 'active') c.conv.status = 'abandoned';
      const id = randomUUID();
      const conv: S['Conversation'] = {
        id,
        scenario: sc,
        status: 'active',
        turns: [{ index: 0, role: 'partner', text: sc.opening_line, attempt_id: null, audio_url: `/v1/conversations/${id}/turns/0/audio`, recasts: [], latency_ms: null, created_at: iso() }],
        started_at: iso(),
        ended_at: null,
      };
      conversations.set(id, { conv, learnerTurns: 0 });
      send(res, 201, conv);
      return true;
    }
    if ((match = /^\/v1\/conversations\/([^/]+)(?:\/(turns|end)(?:\/(\d+)\/audio)?)?$/.exec(path))) {
      const mc = conversations.get(match[1]);
      if (!mc) {
        problem(res, 404, 'not_found', 'No such conversation');
        return true;
      }
      const c = mc.conv;
      if (!match[2]) send(res, 200, c);
      else if (match[2] === 'turns' && match[3] !== undefined) {
        const turn = c.turns[Number(match[3])];
        if (!turn || turn.role !== 'partner') problem(res, 404, 'not_found', 'No audio');
        else {
          res.setHeader('Content-Type', 'audio/wav');
          res.end(toneWav());
        }
      } else if (match[2] === 'turns' && m === 'POST') {
        if (c.status !== 'active') {
          problem(res, 409, 'invalid_state', 'The partner is still replying');
          return true;
        }
        if (mc.learnerTurns >= c.scenario.max_learner_turns) {
          problem(res, 409, 'invalid_state', 'No turns left');
          return true;
        }
        mc.learnerTurns++;
        const attemptId = randomUUID();
        const turn: S['ConversationTurn'] = { index: c.turns.length, role: 'learner', text: '', attempt_id: attemptId, audio_url: null, recasts: [], latency_ms: null, created_at: iso() };
        c.turns.push(turn);
        send(res, 201, { turn_index: turn.index, attempt_id: attemptId, upload: null });
      } else if (match[2] === 'end' && m === 'POST') {
        c.status = 'ended';
        c.ended_at = c.ended_at ?? iso();
        const words = c.turns.filter((x) => x.role === 'learner').reduce((a, x) => a + x.text.split(/\s+/).filter(Boolean).length, 0);
        send(res, 200, {
          conversation_id: c.id,
          learner_turns: mc.learnerTurns,
          speaking_s: mc.learnerTurns * 6,
          words_spoken: words,
          average_intelligibility_0_100: mc.learnerTurns ? 72 : null,
          focus_words: ['really', 'role'],
          skills_practiced: c.scenario.target_skills,
          text: 'Good answers. Practice "really" and "role": start the R with rounded lips.',
          source: 'template',
        });
      } else problem(res, 400, 'bad_request', 'Unsupported');
      return true;
    }

    // Reports and goals
    if (path === '/v1/reports/weekly') {
      send(res, 200, { reports: [report('2026-W48', 5)], next_cursor: null });
      return true;
    }
    if ((match = /^\/v1\/reports\/weekly\/([^/]+)$/.exec(path))) {
      send(res, 200, report(match[1], 5));
      return true;
    }
    if (path === '/v1/goals/current') {
      if (m === 'PUT') {
        const body = await readJson(req);
        goal = { kind: body.kind as S['GoalKind'], skill_id: (body.skill_id as string | null) ?? null, target: Number(body.target), progress: 42, met: 42 >= Number(body.target) };
      }
      send(res, 200, goal);
      return true;
    }

    // Billing
    if (path === '/v1/billing/entitlements') {
      const e = plan === 'plus' ? ENT_PLUS : ENT_FREE;
      const resets = iso(new Date().setUTCHours(24, 0, 0, 0));
      send(res, 200, {
        plan_id: plan,
        entitlements: e,
        subscription,
        usage: [
          { kind: 'attempts', used: 12, limit: e.daily_attempts, resets_at: resets },
          { kind: 'free_speech_seconds', used: 60, limit: e.daily_free_speech_s, resets_at: resets },
          { kind: 'conversation_turns', used: 3, limit: e.daily_conversation_turns, resets_at: resets },
        ],
      });
      return true;
    }
    if (path === '/v1/billing/checkout' && m === 'POST') {
      const body = await readJson(req);
      if (subscription) problem(res, 409, 'invalid_state', 'Already subscribed');
      else send(res, 201, { url: `${url.origin === 'http://mock' ? '' : url.origin}/__mock/checkout?interval=${body.interval === 'year' ? 'year' : 'month'}` });
      return true;
    }
    if (path === '/v1/billing/portal' && m === 'POST') {
      if (!subscription) problem(res, 404, 'not_found', 'Never subscribed');
      else send(res, 201, { url: '/__mock/portal' });
      return true;
    }

    // DSAR
    if (path === '/v1/me/dsar' && m === 'GET') {
      for (const j of jobs) if (j.kind === 'export' && j.status === 'queued' && Date.now() - Date.parse(j.requested_at) > 1000) Object.assign(j, { status: 'ready', completed_at: iso(), expires_at: iso(Date.now() + 86_400_000), size_bytes: 18_234_567 });
      send(res, 200, { jobs });
      return true;
    }
    if (path === '/v1/me/dsar' && m === 'POST') {
      const body = await readJson(req);
      const kind = body.kind === 'delete' ? 'delete' : 'export';
      if (jobs.some((j) => j.kind === kind && ['scheduled', 'queued', 'running'].includes(j.status))) {
        problem(res, 409, 'invalid_state', 'A request of this kind is already open');
        return true;
      }
      // Both export and deletion re-check the password (the mock account is a password account).
      if (body.password !== MOCK_PASSWORD) {
        problem(res, 403, 'reauth_required', body.password ? 'Wrong password' : 'Confirm your password');
        return true;
      }
      const job: S['DsarJob'] = {
        id: randomUUID(),
        kind,
        status: kind === 'delete' ? 'scheduled' : 'queued',
        requested_at: iso(),
        scheduled_for: kind === 'delete' ? iso(Date.now() + 7 * 86_400_000) : null,
        completed_at: null,
        expires_at: null,
        size_bytes: null,
      };
      jobs.unshift(job);
      send(res, 202, job);
      return true;
    }
    if ((match = /^\/v1\/me\/dsar\/([^/]+)(?:\/(download|cancel))?$/.exec(path))) {
      const job = jobs.find((j) => j.id === match![1]);
      if (!job) problem(res, 404, 'not_found', 'No such job');
      else if (!match[2]) send(res, 200, job);
      else if (match[2] === 'download') {
        if (job.kind !== 'export' || job.status !== 'ready') problem(res, 404, 'not_found', 'Not ready');
        else {
          res.statusCode = 302;
          res.setHeader('Location', '/__mock/export.zip');
          res.end();
        }
      } else if (job.kind === 'delete' && job.status === 'scheduled') {
        job.status = 'cancelled';
        send(res, 200, job);
      } else problem(res, 409, 'invalid_state', 'Only a scheduled deletion can be cancelled');
      return true;
    }
    problem(res, 404, 'not_found', 'Not found');
    return true;
  }

  return { handle, reset, onWsText, onWsBinary };
}
