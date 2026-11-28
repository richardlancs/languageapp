// Core learner loop at 5x the assumed launch traffic (docs/phase3-plan.md item 15):
//   50 concurrent learners at peak, 2.5 scored read attempts/s  ->  250 virtual users, 12.5 attempts/s.
// Each virtual user is one learner with a pre-seeded session (qa/load/seed_users.py): it loads its
// profile and an item page, uploads a recording (multipart), polls the attempt until it is scored (the
// user-visible latency), opens its progress summary, then thinks for ~17 s, so 250 VUs produce ~12.5
// attempts/s. WebSocket streams and conversations are not part of this script (see README).
//
// Env: BASE_URL (default https://localhost:8443), TARGET_IP (container-reachable address of the edge;
//      maps BASE_URL's host), TOKENS (path in the container), WAV (path), VUS (250), HOLD (5m), RAMP (1m),
//      THINK_S (17), MODE (label only: fake|real).
import http from 'k6/http';
import { check, sleep } from 'k6';
import { Trend, Rate, Counter } from 'k6/metrics';
import { SharedArray } from 'k6/data';

const BASE = __ENV.BASE_URL || 'https://localhost:8443';
const VUS = parseInt(__ENV.VUS || '250', 10);
const THINK = parseFloat(__ENV.THINK_S || '17');
const tokens = new SharedArray('tokens', () => JSON.parse(open(__ENV.TOKENS || '/work/tokens.json')));
const wav = open(__ENV.WAV || '/work/fixture.wav', 'b');

const hostsOpt = {};
if (__ENV.TARGET_IP) {
  const u = BASE.replace(/^https?:\/\//, '');
  hostsOpt[u] = `${__ENV.TARGET_IP}:${u.split(':')[1] || '443'}`;
}

export const options = {
  insecureSkipTLSVerify: true, // Caddy's local CA is not in the load generator's trust store
  hosts: hostsOpt,
  scenarios: {
    learners: {
      executor: 'ramping-vus',
      startVUs: 0,
      stages: [
        { duration: __ENV.RAMP || '1m', target: VUS },
        { duration: __ENV.HOLD || '5m', target: VUS },
        { duration: '20s', target: 0 },
      ],
      gracefulRampDown: '30s',
    },
  },
  thresholds: {
    attempt_result_ms: ['p(95)<1500'], // plan: p95 read attempt < 1.5 s
    attempt_ok: ['rate>0.995'],
    http_req_failed: ['rate<0.005'], // plan: error rate < 0.5%
  },
  summaryTrendStats: ['avg', 'med', 'p(90)', 'p(95)', 'p(99)', 'max'],
};

const attemptResult = new Trend('attempt_result_ms', true); // POST accepted -> status scored
const attemptPost = new Trend('attempt_post_ms', true);
const attemptOk = new Rate('attempt_ok');
const attempts = new Counter('attempts');

function auth(token) {
  return { headers: { Authorization: `Bearer ${token}` } };
}

export function setup() {
  // One page of items shared by every VU.
  const r = http.get(`${BASE}/v1/items?type=sentence&limit=20`, auth(tokens[0].token));
  if (r.status !== 200) throw new Error(`items: ${r.status} ${r.body}`);
  const ids = r.json('items').map((i) => i.id);
  if (ids.length === 0) throw new Error('no items seeded');
  return { ids };
}

export default function (data) {
  const me = tokens[(__VU - 1) % tokens.length];
  const p = auth(me.token);

  check(http.get(`${BASE}/v1/me`, p, { tags: { name: 'GET /v1/me' } }), { 'me 200': (r) => r.status === 200 });
  check(http.get(`${BASE}/v1/items?type=sentence&limit=20`, p, { tags: { name: 'GET /v1/items' } }), { 'items 200': (r) => r.status === 200 });

  const item = data.ids[(__VU + __ITER) % data.ids.length];
  const form = { item_id: item, audio: http.file(wav, 'a.wav', 'audio/wav') };
  const t0 = Date.now();
  const post = http.post(`${BASE}/v1/attempts`, form, { headers: p.headers, tags: { name: 'POST /v1/attempts' } });
  attemptPost.add(Date.now() - t0);
  attempts.add(1);
  let ok = post.status === 202;
  if (ok) {
    const id = post.json('attempt_id');
    let status = 'queued';
    for (let i = 0; i < 40 && status !== 'scored' && status !== 'failed'; i++) {
      sleep(0.15);
      const g = http.get(`${BASE}/v1/attempts/${id}`, { headers: p.headers, tags: { name: 'GET /v1/attempts/{id}' } });
      if (g.status === 200) status = g.json('status');
    }
    ok = status === 'scored';
    if (ok) attemptResult.add(Date.now() - t0);
  }
  attemptOk.add(ok);

  check(http.get(`${BASE}/v1/progress/summary`, p, { tags: { name: 'GET /v1/progress/summary' } }), { 'summary 200': (r) => r.status === 200 });
  sleep(THINK * (0.7 + Math.random() * 0.6));
}
