#!/usr/bin/env python3
"""Generate the Grafana dashboards in infra/observability/grafana/dashboards/ (stdlib only).

    python3 -I scripts/gen_dashboards.py

Edit the panel lists below and rerun; the JSON files are committed. Panels on edge metrics
(caddy_http_*) work with the binaries as they are; panels on clearspeak_* series fill in once the
binaries call clearspeak_telemetry::init (docs/runbooks/observability.md).
"""
import json
import pathlib

OUT = pathlib.Path(__file__).resolve().parents[1] / "infra/observability/grafana/dashboards"
PROM = {"type": "prometheus", "uid": "prometheus"}
LOKI = {"type": "loki", "uid": "loki"}


def q(expr, legend="", ds=PROM):
    return {"datasource": ds, "expr": expr, "legendFormat": legend, "refId": "A"}


def panel(pid, title, targets, x, y, w=12, h=8, unit="short", kind="timeseries", desc="", thresholds=None):
    for i, t in enumerate(targets):
        t["refId"] = chr(65 + i)
    p = {
        "id": pid, "type": kind, "title": title, "description": desc,
        "datasource": targets[0]["datasource"], "targets": targets,
        "gridPos": {"x": x, "y": y, "w": w, "h": h},
        "fieldConfig": {"defaults": {"unit": unit}, "overrides": []},
        "options": {"legend": {"displayMode": "list", "placement": "bottom"}},
    }
    if thresholds:
        p["fieldConfig"]["defaults"]["thresholds"] = {"mode": "absolute", "steps": thresholds}
        p["fieldConfig"]["defaults"]["custom"] = {"thresholdsStyle": {"mode": "line"}}
    return p


def hq(metric, quant, sel="", by=""):
    grp = f"le,{by}" if by else "le"
    return f'histogram_quantile({quant}, sum by ({grp}) (rate({metric}_bucket{{{sel}}}[$__rate_interval])))'


def dash(uid, title, panels):
    return {
        "uid": uid, "title": title, "schemaVersion": 39, "version": 1, "editable": True,
        "tags": ["clearspeak"], "time": {"from": "now-1h", "to": "now"}, "refresh": "10s",
        "timezone": "browser", "panels": panels,
    }


PUB = 'server="public"'
SCO = 'server="scoring"'
red = [{"color": "green", "value": None}, {"color": "red", "value": 1.5}]

request = dash("cs-request-latency", "Clearspeak - request latency", [
    panel(1, "Public request rate by status", [q(f'sum by (code) (rate(caddy_http_request_duration_seconds_count{{{PUB}}}[$__rate_interval]))', "{{code}}")], 0, 0, unit="reqps"),
    panel(2, "Public latency p50 / p95 / p99 (edge)", [
        q(hq("caddy_http_request_duration_seconds", 0.5, PUB), "p50"),
        q(hq("caddy_http_request_duration_seconds", 0.95, PUB), "p95"),
        q(hq("caddy_http_request_duration_seconds", 0.99, PUB), "p99")], 12, 0, unit="s", thresholds=red,
        desc="Edge view of every public request, including web assets. Read attempt budget: p95 < 1.5 s."),
    panel(3, "API latency p95 by route (gateway)", [q(hq("clearspeak_http_request_duration_seconds", 0.95, "", "route"), "{{route}}")], 0, 8, unit="s",
          desc="Needs the gateway to call clearspeak_telemetry::init and use the http_metrics layer."),
    panel(4, "API requests per second by route (gateway)", [q('sum by (route) (rate(clearspeak_http_requests_total[$__rate_interval]))', "{{route}}")], 12, 8, unit="reqps"),
    panel(5, "In-flight requests (edge)", [q('sum(caddy_http_request_in_flight{server="public"})', "in flight")], 0, 16),
    panel(6, "Response size p95 (edge)", [q(hq("caddy_http_response_size_bytes", 0.95, PUB), "p95")], 12, 16, unit="bytes"),
])

scoring = dash("cs-scoring-attempts", "Clearspeak - scoring and attempts", [
    panel(1, "Scoring call latency p50 / p95 (edge balancer)", [
        q(hq("caddy_http_request_duration_seconds", 0.5, SCO), "p50"),
        q(hq("caddy_http_request_duration_seconds", 0.95, SCO), "p95")], 0, 0, unit="s", thresholds=red,
        desc="Every gateway to scoring gRPC call passes the edge balancer. Hard timeout 1.5 s."),
    panel(2, "Scoring calls per second and failures", [
        q(f'sum(rate(caddy_http_request_duration_seconds_count{{{SCO}}}[$__rate_interval]))', "calls/s"),
        q(f'sum(rate(caddy_http_request_duration_seconds_count{{{SCO},code=~"5.."}}[$__rate_interval]))', "5xx/s")], 12, 0, unit="reqps"),
    panel(3, "Latency budget by stage p95 (gateway)", [q(hq("clearspeak_stage_duration_seconds", 0.95, "", "stage"), "{{stage}}")], 0, 8, unit="s"),
    panel(4, "Scoring RPC latency p95 by outcome (gateway)", [q(hq("clearspeak_scoring_duration_seconds", 0.95, "", "outcome"), "{{outcome}}")], 12, 8, unit="s"),
    panel(5, "Attempts per second by kind and outcome", [q('sum by (kind, outcome) (rate(clearspeak_attempts_total[$__rate_interval]))', "{{kind}} {{outcome}}")], 0, 16, unit="ops"),
    panel(6, "LLM latency p95 by provider", [q(hq("clearspeak_llm_duration_seconds", 0.95, "", "provider"), "{{provider}}")], 12, 16, unit="s"),
    panel(7, "ASR / TTS real-time factor p95", [q(hq("clearspeak_realtime_factor", 0.95, "", "component"), "{{component}}")], 0, 24,
          desc="Processing time / audio duration. Below 1 is faster than real time."),
    panel(8, "Scoring replicas running", [q('count(container_cpu_utilization_ratio{container_name=~".*scoring.*"})', "replicas")], 12, 24, kind="stat",
          desc="Containers whose name contains scoring (docker_stats via the collector)."),
])

errors = dash("cs-errors-queues", "Clearspeak - errors, queues, resources", [
    panel(1, "5xx ratio at the edge", [q(f'sum(rate(caddy_http_request_duration_seconds_count{{{PUB},code=~"5.."}}[$__rate_interval])) / clamp_min(sum(rate(caddy_http_request_duration_seconds_count{{{PUB}}}[$__rate_interval])), 1e-9)', "5xx ratio")], 0, 0, unit="percentunit",
          thresholds=[{"color": "green", "value": None}, {"color": "red", "value": 0.005}], desc="Launch target: error rate < 0.5%."),
    panel(2, "Errors by API code (gateway)", [q('sum by (code) (rate(clearspeak_errors_total[$__rate_interval]))', "{{code}}")], 12, 0, unit="ops"),
    panel(3, "Queue depth and lag", [
        q('clearspeak_queue_depth', "depth {{queue}}"), q('clearspeak_queue_lag_seconds', "lag s {{queue}}")], 0, 8),
    panel(4, "JetStream pending messages by consumer", [q('max by (consumer_name) (jetstream_consumer_num_pending)', "{{consumer_name}}")], 12, 8),
    panel(5, "Postgres connections and database size", [
        q('sum(pg_stat_activity_count)', "connections"), q('sum(pg_database_size_bytes{datname!~"template.*|postgres"})', "db bytes")], 0, 16),
    panel(6, "Container CPU % (docker_stats)", [q('container_cpu_utilization_ratio', "{{container_name}}")], 12, 16, unit="percent"),
    panel(7, "Container memory % of limit", [q('container_memory_percent_ratio', "{{container_name}}")], 0, 24, unit="percent"),
    panel(8, "Error logs (Loki)", [q('{service=~"api-gateway|scoring|edge"} |~ "(?i)error|panic|WARN"', "", LOKI)], 12, 24, kind="logs"),
])

OUT.mkdir(parents=True, exist_ok=True)
for name, d in [("request-latency", request), ("scoring-attempts", scoring), ("errors-queues", errors)]:
    (OUT / f"{name}.json").write_text(json.dumps(d, indent=1) + "\n")
    print("wrote", name)
