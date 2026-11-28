# Load test results (local, 2026-11-28)

Machine: Apple M5 Max shared with an ML training job (host load average 8 to 16 on 18 cores during
the runs, see `conditions.txt` in each run directory). Docker Desktop VM: 18 CPUs, 7.7 GiB RAM, so the whole
stack including observability shares 7.7 GiB. Prod profile, one api-gateway, one Postgres, TLS edge.
Traffic: 250 virtual learners (5x), about 12.5 attempts/s, 1 min ramp, hold as stated. Numbers are
from this loaded machine and are not tuned or loosened.

## Run 1: fake scoring (gateway, edge, Postgres, S3 capacity) - PASS

Fake scorer (`qa/e2e/fake_scorer.py`, 120 ms per call), 1 replica, 5 min hold, 250 VUs.

| Metric | Result | Target |
|---|---|---|
| Attempts completed | 5089 (12.77/s) | 12.5/s |
| attempt POST to scored, p50 / p95 / p99 | 160 ms / 308 ms / 313 ms (max 371 ms) | p95 < 1500 ms |
| Attempt success | 100% (5089 of 5089) | |
| HTTP error rate | 0.00% (0 of 25718 requests, 64.6 req/s) | < 0.5% |
| All endpoints p95 | 8.5 ms | |
| Peak CPU / memory | gateway 13% / 44 MiB, Postgres 17% / 148 MiB, edge 5% / 106 MiB, S3 13% / 476 MiB | |

The 160 ms median is the fake's 120 ms plus the client poll interval (150 ms). The stack itself has a
large margin at 5x; the gateway is nowhere near its 2 CPU limit.

## Run 2: real scoring (A.int8.onnx), 1 replica - FAIL at 5x

Real model and lexicon, `INFERENCE_THREADS=2`, `SCORING_CPUS=4`, 1 replica, 5 min hold, 250 VUs.
Only 0.36% of attempts scored within the 1.5 s deadline (17 of 4714); `scoring did not finish within
the 1500 ms deadline` for the rest; p95 of the successful ones 1.41 s; HTTP error rate 0% (failed
attempts are an application status, not an HTTP error). Scoring CPU pinned at about 194% (its thread
share), 1.4 GiB RSS.

## Run 3: real scoring, 4 replicas (`scripts/prod.sh scale scoring 4`), 3 min hold, 250 VUs - FAIL at 5x

6.3% of attempts scored (195 of 3091); successful p50 318 ms, p95 1.01 s. Each replica pinned at
about 192% CPU (8 cores of scoring in total), 0.7 to 1.1 GiB each.

## Run 4: real scoring, 4 replicas, lower load (same stack, 90 s hold)

| Load | Attempts/s | Scored within 1.5 s | p50 | p95 |
|---|---|---|---|---|
| 1x (50 VUs) | 2.26 | 86.1% (292 of 339) | 316 ms | 878 ms |
| 2x (100 VUs) | 4.56 | 86.7% (595 of 686) | 315 ms | 626 ms |

## What this says

- Edge, gateway, Postgres and S3 handle 5x launch traffic with margin (run 1).
- On this Mac, real scoring does not sustain 12.5 attempts/s: a single attempt takes about 250 to
  320 ms of model time when the host is quiet, and the host was not quiet. Capacity of 4 replicas on
  8 cores (shared with the training job) is between 4.5 and 12.5 attempts/s, not enough for the 5x target
  and only 86% at 1x and 2x. Cold-start and CPU contention account for the 13% failures at low load;
  not separated here because the machine could not be quieted.
- **Finding for the scoring service (not edited here):** a call that exceeds the gateway's deadline keeps
  running in scoring (no cancellation, no load shedding), so overload turns into a backlog that
  outlives the traffic (replicas stayed at 190% CPU and kept logging deadline errors after the run).
  Scoring should honour gRPC cancellation or bound its queue and answer `RESOURCE_EXHAUSTED` quickly.
- Real capacity planning belongs on dedicated hardware (GPU or a quiet CPU node): measure attempts/s
  per replica there, then size replicas = 12.5 / that number.
- Not run: free-speech streams (25 at 5x) and conversations (15 at 5x); see `README.md`. The "concurrent
  conversations under the 2.5 s turn budget" number needs the integrated ASR, LLM and TTS stack.
