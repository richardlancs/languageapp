#!/usr/bin/env python3
"""Core-loop smoke test against a running api-gateway + scoring (stdlib only).

Registers a learner, confirms age and consents, picks a sentence item, uploads one of its
reference WAVs through the presigned flow, uploads a speechocean762 clip as multipart, and
prints the attempt.result frames from /v1/ws with upload-to-result latency.

    API=http://127.0.0.1:8080 DATABASE_URL=postgres://... python3 -I scripts/smoke_core_loop.py
"""
import json, os, socket, base64, struct, sys, time, urllib.request, urllib.error, uuid

API = os.environ.get("API", "http://127.0.0.1:8080")
HOST, PORT = API.split("//")[1].split(":")[0], int(API.rsplit(":", 1)[1])
SO762 = os.environ.get("SO762_WAV", os.path.expanduser("~/languageapp-phase0-speech-ai/ml/data/speechocean762/WAVE/SPEAKER0003/000030012.WAV"))

def http(method, path, body=None, token=None, ct="application/json", raw=None, url=None, headers=None):
    data = raw if raw is not None else (json.dumps(body).encode() if body is not None else None)
    req = urllib.request.Request(url or API + path, data=data, method=method)
    if data is not None and ct:
        req.add_header("Content-Type", ct)
    if token:
        req.add_header("Authorization", "Bearer " + token)
    for k, v in (headers or {}).items():
        req.add_header(k, v)
    try:
        with urllib.request.urlopen(req) as r:
            b = r.read()
            return r.status, (json.loads(b) if b and r.headers.get("content-type", "").endswith("json") else b)
    except urllib.error.HTTPError as e:
        b = e.read()
        try:
            return e.code, json.loads(b or b"null")
        except ValueError:
            print("HTTP", e.code, b[:400]); raise

class WS:
    def __init__(self, token):
        self.s = socket.create_connection((HOST, PORT))
        key = base64.b64encode(os.urandom(16)).decode()
        self.s.sendall((f"GET /v1/ws HTTP/1.1\r\nHost: {HOST}:{PORT}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                        f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Protocol: clearspeak.v1\r\n"
                        f"Authorization: Bearer {token}\r\n\r\n").encode())
        resp = b""
        while b"\r\n\r\n" not in resp:
            resp += self.s.recv(1)
        assert resp.startswith(b"HTTP/1.1 101"), resp
        self.buf = b""
    def _read(self, n):
        while len(self.buf) < n:
            self.buf += self.s.recv(65536)
        out, self.buf = self.buf[:n], self.buf[n:]
        return out
    def recv(self):
        h = self._read(2)
        ln = h[1] & 0x7F
        if ln == 126: ln = struct.unpack(">H", self._read(2))[0]
        elif ln == 127: ln = struct.unpack(">Q", self._read(8))[0]
        payload = self._read(ln)
        return h[0] & 0x0F, payload

def wait_result(ws, attempt_id):
    seen = []
    while True:
        op, p = ws.recv()
        if op != 1: continue
        m = json.loads(p)
        if m["payload"].get("attempt_id") != attempt_id: continue
        seen.append((time.perf_counter(), m))
        if m["type"] == "attempt.result" or m["payload"].get("status") == "failed":
            return seen

def prosody(attempt_id):
    """GET /v1/attempts/{id}/prosody, waiting briefly (it is stored with the scores)."""
    for _ in range(20):
        st, d = http("GET", f"/v1/attempts/{attempt_id}/prosody", token=tok)
        if st == 200:
            voiced = sum(1 for f in d["learner_f0_hz"] if f is not None)
            ref = d["reference_f0_hz"]
            print(f"prosody 200: model {d['model_version']}, {len(d['learner_f0_hz'])} frames x {d['frame_ms']} ms "
                  f"({voiced} voiced), reference {'%d frames' % len(ref) if ref is not None else 'none'}, "
                  f"{len(d['syllables'])} syllables, nuclear {d['nuclear_stress']}")
            return d
        time.sleep(0.1)
    print("prosody:", st, d)
    return None

def trim(result):
    return {
        "overall_0_100": result["overall_0_100"], "model_version": result["model_version"],
        "audio_quality": result["audio_quality"],
        "words": [{"text": w["text"], "score": w["score_0_100"], "ms": [w["start_ms"], w["end_ms"]],
                   "phones": [f'{p["expected"]}->{p["recognized"]}:{p["score_0_100"]}{"!"+p["error"] if p["error"] else ""}' for p in w["phones"]]}
                  for w in result["words"]],
    }

email = f"e2e-{uuid.uuid4().hex[:8]}@example.com"
c = lambda t: {"type": t, "policy_version": "2026-11-01", "granted": True}
st, auth = http("POST", "/v1/auth/register", {"email": email, "password": "correct-horse-battery-staple", "l1": "zh",
    "age_confirmed": True, "consents": [c("terms_of_service"), c("privacy_policy"), c("audio_processing")]})
assert st == 201, auth
tok = auth["token"]
st, me = http("PATCH", "/v1/me", {"age_confirmed": True, "target_accent": "us",
    "consents": [{"type": "model_training", "policy_version": "2026-11-01", "granted": False}]}, tok, ct="application/merge-patch+json")
print("register 201, PATCH /v1/me", st, "age_confirmed", me["age_confirmed"], "audio_processing", me["consents"][2]["granted"])

st, page = http("GET", "/v1/items?type=sentence&limit=1", token=tok)
item = page["items"][0]
ref = next(r for r in item["reference_audio"] if r["accent"] == "us")
print("item", item["content_id"], repr(item["text"]), "words", len(item["words"]), "ref", ref["voice"])
st, wav = http("GET", "", url=ref["url"])
print("reference audio GET via presigned URL:", st, len(wav), "bytes")

ws = WS(tok)
out = {}
# 1) presigned flow with the reference WAV
st, created = http("POST", "/v1/attempts", {"item_id": item["id"], "audio": {"content_type": "audio/wav", "size_bytes": len(wav)}}, tok,
                   headers={"Idempotency-Key": str(uuid.uuid4())})
assert st == 201, created
aid = created["attempt_id"]
t0 = time.perf_counter()
st, _ = http("PUT", "", url=created["upload"]["url"], raw=wav, ct=None, headers=created["upload"]["headers"])
t_put = time.perf_counter()
st2, view = http("POST", f"/v1/attempts/{aid}/upload-complete", token=tok, raw=b"", ct=None)
seen = wait_result(ws, aid)
t1 = seen[-1][0]
print(f"\n[presigned] PUT {st} ({(t_put-t0)*1000:.0f} ms), upload-complete {st2}, ws: " + " -> ".join(
    m["payload"].get("status") or m["type"] for _, m in seen))
print(f"[presigned] upload start -> attempt.result: {(t1-t0)*1000:.0f} ms (upload-complete -> result: {(t1-t_put)*1000:.0f} ms)")
res = seen[-1][1]["payload"]
print(json.dumps({"result": trim(res["result"]), "feedback": res["feedback"][:2]}, separators=(",", ":")))
print("prosody score:", res["result"].get("prosody"))
prosody(aid)

# 2) multipart with a speechocean762 test clip (L1 zh speaker); needs the ad-hoc item
#    INSERT INTO items (content_id, kind, text, level, l1_tags) VALUES
#    ('so762-000030012', 'sentence', 'Mark is going to see elephant.', 'A2', '{zh}');
if not os.path.exists(SO762):
    sys.exit(0)
so = open(SO762, "rb").read()
st, page = http("GET", "/v1/items?l1=zh&type=sentence&limit=100", token=tok)
so_item = next(i for i in page["items"] if i["content_id"] == "so762-000030012") if any(i["content_id"] == "so762-000030012" for i in page["items"]) else None
if so_item is None:
    import subprocess
    so_id = subprocess.check_output(["psql", "-tA", os.environ["DATABASE_URL"], "-c",
        "SELECT id FROM items WHERE content_id = 'so762-000030012'"]).decode().strip()
else:
    so_id = so_item["id"]
bnd = "e2eBoundary"
body = (f"--{bnd}\r\nContent-Disposition: form-data; name=\"item_id\"\r\n\r\n{so_id}\r\n"
        f"--{bnd}\r\nContent-Disposition: form-data; name=\"audio\"; filename=\"a.wav\"\r\nContent-Type: audio/wav\r\n\r\n").encode() + so + f"\r\n--{bnd}--\r\n".encode()
t0 = time.perf_counter()
st, created = http("POST", "/v1/attempts", token=tok, raw=body, ct=f"multipart/form-data; boundary={bnd}")
assert st == 202, created
seen = wait_result(ws, created["attempt_id"])
t1 = seen[-1][0]
print(f"\n[multipart so762 000030012, 'MARK IS GOING TO SEE ELEPHANT'] {len(so)} bytes, ws: " + " -> ".join(
    m["payload"].get("status") or m["type"] for _, m in seen))
print(f"[multipart] request start -> attempt.result: {(t1-t0)*1000:.0f} ms")
res = seen[-1][1]["payload"]
print(json.dumps({"result": trim(res["result"]), "feedback": res["feedback"][:3]}, separators=(",", ":")) if "result" in res else json.dumps(res))
st, a = http("GET", f"/v1/attempts/{created['attempt_id']}", token=tok)
print("GET attempt:", st, a["status"], "feedback tips:", len(a["feedback"]))
prosody(created["attempt_id"])
