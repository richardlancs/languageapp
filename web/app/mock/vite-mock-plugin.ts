/**
 * Dev-only mock layer used when MOCK=1.
 *
 * - REST goes to the Prism mock of openapi/openapi.yaml (see openapi/README.md).
 * - This plugin adds what Prism cannot do: session and CSRF cookies on register/login/logout,
 *   the X-CSRF-Token double-submit check, `Prefer: code=202` for multipart attempts, and a
 *   WebSocket stub on /v1/ws that replays the examples in openapi/ws-messages.schema.json.
 * - POST /__mock/scenario {"scenario": "scored" | "scoring_timeout" | "ws_silent"} switches what
 *   the WebSocket sends for the next attempts (used by the e2e tests).
 */
import { randomBytes, randomUUID } from 'node:crypto';
import { readFileSync } from 'node:fs';
import type { IncomingMessage, ServerResponse } from 'node:http';
import { fileURLToPath } from 'node:url';
import type { Plugin, ProxyOptions } from 'vite';
import { WebSocket, WebSocketServer } from 'ws';

type Scenario = 'scored' | 'scoring_timeout' | 'ws_silent';
type WsExample = { type: string; id: string; ts: string; payload: Record<string, unknown> };

const schemaPath = fileURLToPath(new URL('../../../openapi/ws-messages.schema.json', import.meta.url));

function loadExamples(): { status: WsExample[]; result: WsExample[] } {
  const schema = JSON.parse(readFileSync(schemaPath, 'utf8')) as {
    $defs: Record<string, { examples?: WsExample[] }>;
  };
  return {
    status: schema.$defs.AttemptStatusMessage?.examples ?? [],
    result: schema.$defs.AttemptResultMessage?.examples ?? [],
  };
}

function parseCookies(header: string | undefined): Record<string, string> {
  const out: Record<string, string> = {};
  for (const part of (header ?? '').split(';')) {
    const i = part.indexOf('=');
    if (i > 0) out[part.slice(0, i).trim()] = decodeURIComponent(part.slice(i + 1).trim());
  }
  return out;
}

function problem(res: ServerResponse, status: number, code: string, title: string, detail: string | null) {
  res.statusCode = status;
  res.setHeader('Content-Type', 'application/problem+json');
  res.end(
    JSON.stringify({ type: `https://clearspeak.app/problems/${code}`, title, status, code, detail, instance: null, errors: [] }),
  );
}

const UNSAFE = new Set(['POST', 'PUT', 'PATCH', 'DELETE']);
const PRE_SESSION = new Set(['/v1/auth/register', '/v1/auth/login']);

export function createMock(prismUrl: string) {
  let scenario: Scenario = 'scored';
  const sockets = new Set<WebSocket>();
  const wss = new WebSocketServer({ noServer: true, handleProtocols: (protocols) => (protocols.has('clearspeak.v1') ? 'clearspeak.v1' : false) });

  wss.on('connection', (ws) => {
    sockets.add(ws);
    ws.on('close', () => sockets.delete(ws));
    ws.on('message', (data) => {
      try {
        const msg = JSON.parse(String(data)) as { type?: string; id?: string };
        if (msg.type === 'ping' && msg.id) {
          ws.send(JSON.stringify({ type: 'pong', id: randomUUID(), ts: new Date().toISOString(), payload: { in_reply_to: msg.id } }));
        }
      } catch {
        // ignore malformed frames in the stub
      }
    });
  });

  function broadcast(example: WsExample | undefined) {
    if (!example) return;
    const frame = JSON.stringify({ ...example, id: randomUUID(), ts: new Date().toISOString() });
    for (const ws of sockets) if (ws.readyState === WebSocket.OPEN) ws.send(frame);
  }

  function onAttemptCreated() {
    if (scenario === 'ws_silent') return;
    const ex = loadExamples();
    setTimeout(() => broadcast(ex.status[0]), 300);
    setTimeout(() => broadcast(scenario === 'scoring_timeout' ? ex.status[1] : ex.result[0]), 900);
  }

  const proxy: ProxyOptions = {
    target: prismUrl,
    changeOrigin: true,
    configure(p) {
      p.on('proxyReq', (proxyReq, req) => {
        const ct = String(req.headers['content-type'] ?? '');
        if (req.method === 'POST' && req.url === '/v1/attempts' && ct.startsWith('multipart/form-data')) {
          // The contract returns 202 for the multipart path; Prism would otherwise pick 201.
          proxyReq.setHeader('Prefer', 'code=202');
        }
      });
      p.on('proxyRes', (proxyRes, req) => {
        const status = proxyRes.statusCode ?? 500;
        const ok = status >= 200 && status < 300;
        const path = (req.url ?? '').split('?')[0];
        if (ok && req.method === 'POST' && PRE_SESSION.has(path)) {
          const csrf = randomBytes(16).toString('hex');
          proxyRes.headers['set-cookie'] = [
            'cs_session=mock-session; Path=/; HttpOnly; SameSite=Lax',
            `cs_csrf=${csrf}; Path=/; SameSite=Lax`,
          ];
        }
        if (req.method === 'POST' && path === '/v1/auth/logout') {
          proxyRes.headers['set-cookie'] = ['cs_session=; Path=/; Max-Age=0', 'cs_csrf=; Path=/; Max-Age=0'];
        }
        if (status === 202 && req.method === 'POST' && path === '/v1/attempts') onAttemptCreated();
      });
    },
  };

  function middleware(req: IncomingMessage, res: ServerResponse, next: () => void) {
    const url = req.url ?? '';
    if (url === '/__mock/scenario' && req.method === 'POST') {
      let body = '';
      req.on('data', (c: Buffer) => (body += String(c)));
      req.on('end', () => {
        try {
          scenario = (JSON.parse(body) as { scenario: Scenario }).scenario;
          res.statusCode = 204;
          res.end();
        } catch {
          res.statusCode = 400;
          res.end();
        }
      });
      return;
    }
    const path = url.split('?')[0];
    if (path.startsWith('/v1/') && UNSAFE.has(req.method ?? '') && !PRE_SESSION.has(path)) {
      const cookies = parseCookies(req.headers.cookie);
      if (cookies.cs_session && (!cookies.cs_csrf || req.headers['x-csrf-token'] !== cookies.cs_csrf)) {
        problem(res, 403, 'forbidden', 'CSRF check failed', 'Missing or wrong X-CSRF-Token header.');
        return;
      }
    }
    next();
  }

  const plugin: Plugin = {
    name: 'clearspeak-mock',
    configureServer(server) {
      server.middlewares.use(middleware);
      server.httpServer?.on('upgrade', (req, socket, head) => {
        if (!(req.url ?? '').startsWith('/v1/ws')) return;
        if (!parseCookies(req.headers.cookie).cs_session) {
          socket.write('HTTP/1.1 401 Unauthorized\r\nConnection: close\r\n\r\n');
          socket.destroy();
          return;
        }
        wss.handleUpgrade(req, socket, head, (ws) => wss.emit('connection', ws, req));
      });
    },
  };

  return { plugin, proxy };
}
