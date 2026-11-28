#!/usr/bin/env python3
"""End-to-end check of the Clearspeak core loop against a RUNNING api-gateway + scoring service.

Flow: register -> PATCH /v1/me -> list items -> upload a WAV (multipart, and presigned PUT when
E2E_PRESIGNED=1) -> read `attempt.status` / `attempt.result` frames from /v1/ws -> GET the attempt.
Every HTTP body is validated against openapi/openapi.yaml and every WebSocket frame against
openapi/ws-messages.schema.json.

Modes (picked by --mode, default `auto`):
  fake   a fake scorer is behind the gateway (CI). Asserts lifecycle + schemas + the latency budget.
  real   the real model is behind the gateway (CLEARSPEAK_ML_DIR set). Same, plus asserts the model
         scored the so762 clip sensibly (the word list matches the prompt, overall in [0,100]).
  fail   the scorer answers UNAVAILABLE. Asserts the attempt ends `failed` with a schema-valid
         AttemptFailure on the WebSocket and in GET /v1/attempts/{id}.

    API=http://127.0.0.1:8080 python3 qa/e2e/core_loop.py --mode fake

Env: API (default http://127.0.0.1:8080), E2E_BUDGET_MS (default 1500), E2E_WAV (WAV to upload;
default: a synthetic 2 s clip, or the so762 clip in real mode), E2E_ITEM_CONTENT_ID,
E2E_PRESIGNED=1 (also exercise the presigned PUT flow; needs S3 behind the gateway).
"""
import argparse
import asyncio
import json
import math
import os
import pathlib
import random
import struct
import sys
import time
import urllib.error
import urllib.request
import uuid
import wave
import io

import jsonschema
import referencing
import referencing.jsonschema
import websockets
import yaml

ROOT = pathlib.Path(__file__).resolve().parents[2]
API = os.environ.get("API", "http://127.0.0.1:8080").rstrip("/")
BUDGET_MS = int(os.environ.get("E2E_BUDGET_MS", "1500"))
POLICY = "2026-11-01"
SO762_ID = "000030012"
SO762_TEXT = "MARK IS GOING TO SEE ELEPHANT"

OPENAPI = yaml.safe_load((ROOT / "openapi/openapi.yaml").read_text())
WS_SCHEMA = json.loads((ROOT / "openapi/ws-messages.schema.json").read_text())


def validate_openapi(name, instance):
    schema = dict(OPENAPI)
    schema["$ref"] = f"#/components/schemas/{name}"
    jsonschema.Draft202012Validator(schema, format_checker=jsonschema.FormatChecker()).validate(instance)


def validate_ws(msg):
    resource = referencing.Resource.from_contents(OPENAPI, default_specification=referencing.jsonschema.DRAFT202012)
    registry = referencing.Registry().with_resource("https://clearspeak.app/schemas/openapi.yaml", resource)
    schema = dict(WS_SCHEMA)
    schema.pop("oneOf", None)
    schema["$ref"] = "#/$defs/ServerMessage"
    jsonschema.Draft202012Validator(schema, registry=registry, format_checker=jsonschema.FormatChecker()).validate(msg)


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
        with urllib.request.urlopen(req, timeout=30) as r:
            b = r.read()
            status, ctype = r.status, r.headers.get("content-type", "")
    except urllib.error.HTTPError as e:
        b, status, ctype = e.read(), e.code, e.headers.get("content-type", "")
    return status, (json.loads(b) if b and "json" in ctype else b)


def check(cond, msg):
    if not cond:
        raise AssertionError(msg)
    print("  ok:", msg)


def synth_wav(seconds=2.0, rate=16000):
    """A 2 s speech-like clip (modulated harmonics + noise); content is irrelevant to the fake scorer."""
    rng = random.Random(7)
    frames = []
    for n in range(int(seconds * rate)):
        t = n / rate
        env = 0.5 * (1 + math.sin(2 * math.pi * 3 * t))
        s = sum(math.sin(2 * math.pi * f * t) / (i + 1) for i, f in enumerate((140, 280, 420, 560)))
        frames.append(int(9000 * env * s / 2 + rng.uniform(-300, 300)))
    buf = io.BytesIO()
    with wave.open(buf, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(rate)
        w.writeframes(struct.pack(f"<{len(frames)}h", *frames))
    return buf.getvalue()


def multipart(item_id, wav):
    bnd = "e2e" + uuid.uuid4().hex
    body = (f'--{bnd}\r\nContent-Disposition: form-data; name="item_id"\r\n\r\n{item_id}\r\n'
            f'--{bnd}\r\nContent-Disposition: form-data; name="audio"; filename="a.wav"\r\n'
            f'Content-Type: audio/wav\r\n\r\n').encode() + wav + f"\r\n--{bnd}--\r\n".encode()
    return body, f"multipart/form-data; boundary={bnd}"


async def collect(ws, attempt_id, terminal_ok=("attempt.result",)):
    """Read frames for one attempt until the result or a `failed` status. Returns [(t, msg)]."""
    seen = []
    while True:
        raw = await ws.recv()
        msg = json.loads(raw)
        validate_ws(msg)  # every server frame must match ws-messages.schema.json
        if msg["payload"].get("attempt_id") != attempt_id:
            continue
        seen.append((time.perf_counter(), msg))
        if msg["type"] in terminal_ok or msg["payload"].get("status") == "failed":
            return seen


def register():
    email = f"e2e-{uuid.uuid4().hex[:10]}@example.com"
    cons = [{"type": t, "policy_version": POLICY, "granted": True}
            for t in ("terms_of_service", "privacy_policy", "audio_processing")]
    st, auth = http("POST", "/v1/auth/register", {"email": email, "password": "correct-horse-battery-staple",
                                                   "l1": "zh", "age_confirmed": True, "consents": cons})
    check(st == 201, f"POST /v1/auth/register -> 201 (got {st})")
    validate_openapi("AuthSession", auth)
    return auth["token"]


async def run(mode):
    real = mode == "real"
    print(f"== core loop e2e, mode={mode}, api={API}, budget={BUDGET_MS} ms")

    st, body = http("GET", "/v1/me")
    check(st == 401 and isinstance(body, dict), "unauthenticated GET /v1/me -> 401 problem")
    validate_openapi("Problem", body)

    token = register()
    st, me = http("PATCH", "/v1/me", {"age_confirmed": True, "target_accent": "us"}, token,
                  ct="application/merge-patch+json")
    check(st == 200, "PATCH /v1/me -> 200")
    validate_openapi("Me", me)

    cid = os.environ.get("E2E_ITEM_CONTENT_ID") or (f"so762-{SO762_ID}" if real else None)
    items, cursor, pages = [], None, 0
    while True:  # follow next_cursor so a specific content_id is found wherever it sorts
        st, page = http("GET", "/v1/items?type=sentence&limit=100" + (f"&cursor={cursor}" if cursor else ""), token=token)
        check(st == 200, "GET /v1/items -> 200")
        validate_openapi("ItemPage", page)
        items += page["items"]
        cursor, pages = page["next_cursor"], pages + 1
        if not cursor or (not cid) or any(i["content_id"] == cid for i in items):
            break
    check(len(items) > 0, f"GET /v1/items returns seeded items ({len(items)} over {pages} page(s))")
    if cid:
        item = next((i for i in items if i["content_id"] == cid), None)
        check(item is not None, f"item {cid} is seeded")
    else:
        item = items[0]
    print(f"  item {item['content_id']!r}: {item['text']!r}")

    wav_path = os.environ.get("E2E_WAV")
    if not wav_path and real:
        ml = os.environ["CLEARSPEAK_ML_DIR"]
        wav_path = f"{ml}/data/speechocean762/WAVE/SPEAKER0003/{SO762_ID}.WAV"
    wav = pathlib.Path(wav_path).read_bytes() if wav_path else synth_wav()
    print(f"  audio: {len(wav)} bytes ({wav_path or 'synthetic'})")

    async with websockets.connect(API.replace("http", "ws", 1) + "/v1/ws", subprotocols=["clearspeak.v1"],
                                  additional_headers={"Authorization": "Bearer " + token}) as ws:
        # ---- multipart upload: request start -> attempt.result is the user-visible latency
        body, ct = multipart(item["id"], wav)
        t0 = time.perf_counter()
        st, created = http("POST", "/v1/attempts", token=token, raw=body, ct=ct)
        check(st == 202, f"multipart POST /v1/attempts -> 202 (got {st}: {created})")
        validate_openapi("AttemptCreated", created)
        seen = await asyncio.wait_for(collect(ws, created["attempt_id"]), timeout=10)
        await finish(mode, seen, t0, token, created["attempt_id"], item, real)

        if os.environ.get("E2E_PRESIGNED") == "1" and mode != "fail":
            st, created = http("POST", "/v1/attempts", {"item_id": item["id"], "audio": {
                "content_type": "audio/wav", "size_bytes": len(wav)}}, token,
                headers={"Idempotency-Key": str(uuid.uuid4())})
            check(st == 201 and created["upload"], "presigned POST /v1/attempts -> 201 with upload target")
            validate_openapi("AttemptCreated", created)
            t0 = time.perf_counter()
            st, _ = http("PUT", "", url=created["upload"]["url"], raw=wav, ct=None, headers=created["upload"]["headers"])
            check(st in (200, 204), f"PUT to presigned URL -> {st}")
            st, _ = http("POST", f"/v1/attempts/{created['attempt_id']}/upload-complete", token=token, raw=b"", ct=None)
            check(st in (200, 202), f"upload-complete -> {st}")
            seen = await asyncio.wait_for(collect(ws, created["attempt_id"]), timeout=10)
            await finish(mode, seen, t0, token, created["attempt_id"], item, real)

    # ---- most likely client errors
    st, body = http("POST", "/v1/attempts", {"item_id": str(uuid.uuid4()), "audio": {
        "content_type": "audio/wav", "size_bytes": 1000}}, token, headers={"Idempotency-Key": str(uuid.uuid4())})
    check(st in (404, 422) and body.get("code"), f"attempt for an unknown item -> {st} problem ({body.get('code')})")
    validate_openapi("Problem", body)
    st, body = http("POST", "/v1/auth/login", {"email": "nobody@example.com", "password": "x" * 12})
    check(st == 401, "login with unknown user -> 401")
    validate_openapi("Problem", body)
    print("== PASS")


async def finish(mode, seen, t0, token, attempt_id, item, real):
    statuses = [m["payload"].get("status") or m["type"] for _, m in seen]
    print("  ws frames:", " -> ".join(statuses))
    last_t, last = seen[-1]
    ms = (last_t - t0) * 1000
    if mode == "fail":
        check(last["type"] == "attempt.status" and last["payload"]["status"] == "failed",
              "scorer outage ends the attempt `failed` over the WebSocket")
        check(last["payload"].get("failure") is not None, "failed status carries an AttemptFailure")
        st, a = http("GET", f"/v1/attempts/{attempt_id}", token=token)
        check(st == 200 and a["status"] == "failed", "GET /v1/attempts/{id} -> failed")
        validate_openapi("Attempt", a)
        return
    check(last["type"] == "attempt.result", "WebSocket delivers attempt.result")
    check(statuses.index("attempt.result") == len(statuses) - 1, "attempt.result is the final frame")
    p = last["payload"]
    res = p["result"]
    check(0 <= res["overall_0_100"] <= 100, f"overall_0_100 in range ({res['overall_0_100']})")
    check(len(res["words"]) >= 1 and all(w["phones"] for w in res["words"]), "result has words with phones")
    expect = [w.upper() for w in item["text"].replace("/", " ").split()]
    check([w["text"].upper().strip(".,?!") for w in res["words"]] == [w.strip(".,?!") for w in expect],
          "scored words match the prompt")
    check(isinstance(p["feedback"], list), f"feedback tips present ({len(p['feedback'])})")
    check(ms <= BUDGET_MS, f"request -> attempt.result in {ms:.0f} ms (budget {BUDGET_MS} ms)")
    st, a = http("GET", f"/v1/attempts/{attempt_id}", token=token)
    check(st == 200 and a["status"] == "scored", "GET /v1/attempts/{id} -> scored")
    validate_openapi("Attempt", a)
    if real:
        check(not res["model_version"].startswith("fake"), f"real model answered ({res['model_version']})")
        check(res["audio_quality"]["too_short"] is False, "audio not flagged too_short")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--mode", choices=["auto", "fake", "real", "fail"], default="auto")
    mode = ap.parse_args().mode
    if mode == "auto":
        mode = "real" if os.environ.get("CLEARSPEAK_ML_DIR") else "fake"
    try:
        asyncio.run(run(mode))
    except (AssertionError, jsonschema.ValidationError, asyncio.TimeoutError) as e:
        print("== FAIL:", repr(e)[:2000])
        sys.exit(1)


if __name__ == "__main__":
    main()
