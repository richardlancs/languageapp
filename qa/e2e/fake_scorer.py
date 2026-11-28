#!/usr/bin/env python3
"""Fake `clearspeak.scoring.v1.Scoring` gRPC server for CI (no model needed).

Mirrors the fake in crates/api-gateway/tests/common/fake_grpc.rs: one word score per target word,
each with a TH->S substitution and a K deletion, deterministic numbers. Stubs are generated from
proto/scoring.proto at start-up, so the fake cannot drift from the frozen contract.

    python fake_scorer.py --addr 127.0.0.1:50051 [--delay-ms 0] [--fail]

Needs `pip install grpcio grpcio-tools` (see qa/requirements.txt).
"""
import argparse
import importlib
import pathlib
import sys
import tempfile
import time
from concurrent import futures

import grpc
from grpc_tools import protoc

ROOT = pathlib.Path(__file__).resolve().parents[2]


def load_stubs():
    out = pathlib.Path(tempfile.mkdtemp(prefix="cs-fake-scorer-"))
    rc = protoc.main(["protoc", f"-I{ROOT / 'proto'}", f"--python_out={out}", f"--grpc_python_out={out}",
                      str(ROOT / "proto" / "scoring.proto")])
    if rc != 0:
        raise SystemExit(f"protoc failed ({rc})")
    sys.path.insert(0, str(out))
    return importlib.import_module("scoring_pb2"), importlib.import_module("scoring_pb2_grpc")


def make_servicer(pb, pb_grpc, delay_ms, fail):
    class Fake(pb_grpc.ScoringServicer):
        def Score(self, request, context):
            if fail:
                context.abort(grpc.StatusCode.UNAVAILABLE, "model not loaded")
            kind = request.WhichOneof("audio")
            if kind == "pcm16_mono_16k" and not request.pcm16_mono_16k:
                context.abort(grpc.StatusCode.INVALID_ARGUMENT, "no audio")
            if kind is None:
                context.abort(grpc.StatusCode.INVALID_ARGUMENT, "no audio")
            if delay_ms:
                time.sleep(delay_ms / 1000)
            words = []
            for i, w in enumerate(x for x in request.target_text.split() if x != "/"):
                start = i * 400
                words.append(pb.WordScore(
                    text=w, start_ms=start, end_ms=start + 400, score_0_100=62,
                    phones=[
                        pb.PhoneScore(expected="TH", recognized="S", start_ms=start, end_ms=start + 200,
                                      gop=-3.25, score_0_100=18, error=pb.PHONE_ERROR_SUBSTITUTION, confidence=0.88),
                        pb.PhoneScore(expected="K", start_ms=start + 200, end_ms=start + 400,
                                      gop=-5.0, score_0_100=5, error=pb.PHONE_ERROR_DELETION, confidence=0.62),
                    ]))
            return pb.ScoringResult(
                attempt_id=request.attempt_id, model_version="fake-scorer-1",
                audio_quality=pb.AudioQuality(snr_db=24.5, clipped=False, too_short=False),
                words=words, overall_0_100=62)
    return Fake()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--addr", default="127.0.0.1:50051")
    ap.add_argument("--delay-ms", type=int, default=0)
    ap.add_argument("--fail", action="store_true", help="answer UNAVAILABLE to every call")
    a = ap.parse_args()
    pb, pb_grpc = load_stubs()
    server = grpc.server(futures.ThreadPoolExecutor(max_workers=4))
    pb_grpc.add_ScoringServicer_to_server(make_servicer(pb, pb_grpc, a.delay_ms, a.fail), server)
    if server.add_insecure_port(a.addr) == 0:
        raise SystemExit(f"cannot bind {a.addr}")
    server.start()
    print(f"fake scorer listening on {a.addr}", flush=True)
    server.wait_for_termination()


if __name__ == "__main__":
    main()
