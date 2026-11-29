#!/usr/bin/env python
"""Render a scorecard.json from `scoring accuracy-eval` as one static HTML page.

    ml/.venv312/bin/python ml/accuracy/render_scorecard.py scorecard.json scorecard.html [--diff base.json]
"""
from __future__ import annotations

import argparse
import html
import json


def fmt(v):
    if v is None:
        return "n/a"
    if isinstance(v, dict):
        return ", ".join(f"{k} {fmt(x)}" for k, x in v.items())
    if isinstance(v, float):
        return f"{v:.3f}".rstrip("0").rstrip(".") if abs(v) < 10 else f"{v:.0f}"
    return html.escape(str(v))


def gate_rows(card, half, base=None):
    rows = []
    bgates = {g["id"]: g for g in base["halves"][half]["gates"]} if base else {}
    for g in card["halves"][half]["gates"]:
        st = "todo" if g["status"] == "todo" else ("pass" if g["pass"] else "fail")
        label = {"todo": "TODO", "pass": "pass", "fail": "FAIL"}[st]
        diff = ""
        if g["id"] in bgates:
            diff = f"<td>{fmt(bgates[g['id']]['value'])}</td>"
        elif base:
            diff = "<td></td>"
        rows.append(
            f"<tr class='{st}'><td>{html.escape(g['id'])}</td><td>{html.escape(g['metric'])}</td>"
            f"<td class='num'>{fmt(g['value'])}</td>{diff}<td>{html.escape(g['gate'])}</td>"
            f"<td><b>{label}</b></td><td class='note'>{html.escape(g['note'])}</td></tr>"
        )
    return "\n".join(rows)


def table(rows, head):
    th = "".join(f"<th>{html.escape(h)}</th>" for h in head)
    body = "".join("<tr>" + "".join(f"<td>{c}</td>" for c in r) + "</tr>" for r in rows)
    return f"<table><tr>{th}</tr>{body}</table>"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("card")
    ap.add_argument("out")
    ap.add_argument("--diff")
    a = ap.parse_args()
    card = json.load(open(a.card))
    base = json.load(open(a.diff)) if a.diff else None
    allh = card["halves"]["all"]
    parts = []
    for half in ("test", "dev", "all"):
        h = card["halves"][half]
        head = "<tr><th>Gate</th><th>Metric</th><th>Value</th>" + ("<th>Base</th>" if base else "") + "<th>Gate</th><th></th><th>Note</th></tr>"
        parts.append(f"<h2>Gates, {half} half ({h['clips']} clips, {h['scored']} scored, {h['scorer_errors']} scorer errors)</h2>"
                     f"<table>{head}{gate_rows(card, half, base)}</table>")
    sep = allh["separation"]["by_rung"]
    parts.append("<h2>Overall score by ladder rung (all clips)</h2>" + table(
        [[r, v["clips"], fmt(v["median"]), ", ".join(f"{s} {fmt(x['median'])} (n={x['clips']})" for s, x in v["by_source"].items())] for r, v in sep.items()],
        ["Rung", "Clips", "Median", "By source"]))
    ot = allh["off_target"]["by_kind"]
    parts.append("<h2>Negatives</h2>" + table(
        [[k, v["clips"], v["caught"], v["scorer_errors"], fmt(v["overall_median"]), fmt(v["share_overall_ge_50"]), fmt(v["share_overall_ge_70"])] for k, v in ot.items()],
        ["Kind", "Clips", "Caught", "Scorer errors", "Median score", "Share score >= 50", "Share score >= 70"]))
    det = allh["detection_by_source"]
    rows = []
    for src, d in det.items():
        for lvl in ("non_native", "wrong"):
            for sh in ("shown", "raw"):
                x = d[lvl][sh]
                rows.append([src, lvl, sh, x["labelled_positive"], x["flagged"], fmt(x["recall"]), fmt(x["precision"])])
    parts.append("<h2>Detection by source</h2>" + table(rows, ["Source", "Positive class", "View", "Labelled", "Flagged", "Recall", "Precision"]))
    rows = []
    for l1, d in allh["per_l1"].items():
        x = d["non_native"]["shown"]
        rows.append([l1, x["labelled_positive"], fmt(x["recall"]), fmt(x["precision"]), fmt(d["recall_gap_below_pooled"])])
    parts.append("<h2>Per L1 (non-native, shown)</h2>" + table(rows, ["L1", "Labelled", "Recall", "Precision", "Gap below pooled recall"]))
    c = allh["confusion_shown"]["pool"]
    parts.append("<h2>Confusion, label by shown verdict (labelled pool)</h2>" + table(
        [[l] + [c[l][s] for s in ("native", "accented", "wrong", "unsure")] for l in ("native", "accented", "wrong")],
        ["Label", "shown native", "shown close", "shown wrong", "unsure"]))
    todo = "".join(f"<li><b>{html.escape(t['item'])}</b>: {html.escape(t['why'])}</li>" for t in card["todo"])
    parts.append(f"<h2>TODO</h2><ul>{todo}</ul>")
    man = "".join(f"<li>{html.escape(str(m['file']))} <code>{m['sha256'][:16]}</code></li>" for m in card["manifests"])
    doc = f"""<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Accent ladder scorecard</title>
<style>
:root{{--bg:#fff;--fg:#1a1a1a;--mut:#555;--line:#ddd;--ok:#e6f4ea;--bad:#fdecea;--todo:#fff4e0}}
@media (prefers-color-scheme: dark){{:root{{--bg:#16181c;--fg:#e8e8e8;--mut:#a0a0a0;--line:#383b42;--ok:#173324;--bad:#3b1d1b;--todo:#3a2e14}}}}
body{{font:14px/1.45 system-ui,sans-serif;background:var(--bg);color:var(--fg);margin:0 auto;max-width:1200px;padding:16px}}
h1{{font-size:22px}}h2{{font-size:16px;margin-top:28px}}
table{{border-collapse:collapse;width:100%;margin:8px 0;display:block;overflow-x:auto}}
th,td{{border:1px solid var(--line);padding:4px 8px;text-align:left;vertical-align:top}}
td.num{{white-space:nowrap}}td.note{{color:var(--mut);font-size:12px}}
tr.pass{{background:var(--ok)}}tr.fail{{background:var(--bad)}}tr.todo{{background:var(--todo)}}
code{{font-size:12px}}.meta{{color:var(--mut)}}
</style></head><body>
<h1>Accent ladder scorecard</h1>
<p class="meta">Model <code>{html.escape(str(card['model_version']))}</code>, classifier <code>{html.escape(str(card['classifier_version']))}</code>.
UI confidence threshold {card['ui_confidence_threshold']}. Strictness requested: {html.escape(str(card['strictness']['requested']))}
(applied: {card['strictness']['applied']}). Wall time {card['wall_seconds']} s.</p>
<p class="meta">Manifests:</p><ul>{man}</ul>
{''.join(parts)}
</body></html>"""
    open(a.out, "w").write(doc)


if __name__ == "__main__":
    main()
