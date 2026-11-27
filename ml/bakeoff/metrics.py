"""Metrics used in the bake-off. Pure Python so it can be unit-tested without torch."""


def edit_ops(ref, hyp):
    """Levenshtein alignment. Returns a list of (op, ref_phone, hyp_phone),
    op in {"C" correct, "S" substitution, "D" deletion, "I" insertion}."""
    n, m = len(ref), len(hyp)
    d = [[0] * (m + 1) for _ in range(n + 1)]
    for i in range(n + 1):
        d[i][0] = i
    for j in range(m + 1):
        d[0][j] = j
    for i in range(1, n + 1):
        for j in range(1, m + 1):
            d[i][j] = min(d[i - 1][j] + 1, d[i][j - 1] + 1, d[i - 1][j - 1] + (ref[i - 1] != hyp[j - 1]))
    ops, i, j = [], n, m
    while i > 0 or j > 0:
        if i > 0 and j > 0 and d[i][j] == d[i - 1][j - 1] + (ref[i - 1] != hyp[j - 1]):
            ops.append(("C" if ref[i - 1] == hyp[j - 1] else "S", ref[i - 1], hyp[j - 1]))
            i, j = i - 1, j - 1
        elif i > 0 and d[i][j] == d[i - 1][j] + 1:
            ops.append(("D", ref[i - 1], None))
            i -= 1
        else:
            ops.append(("I", None, hyp[j - 1]))
            j -= 1
    return ops[::-1]


def per(pairs):
    """Phone error rate over a list of (ref_phones, hyp_phones)."""
    errs = tot = 0
    for ref, hyp in pairs:
        errs += sum(op != "C" for op, _, _ in edit_ops(ref, hyp))
        tot += len(ref)
    return errs / max(tot, 1)


def mdd_prf(items):
    """Mispronunciation detection and diagnosis, the standard L2-ARCTIC protocol.
    items: list of (canonical, actual_human, recognized), each a phone list.
    A phone is a true mispronunciation if human != canonical; detected if recognized != canonical.
    Returns precision, recall, F1 and diagnosis accuracy (right wrong-phone among true detections)."""
    tp = fp = fn = diag_ok = 0
    for canon, human, rec in items:
        h = {i: a for i, (op, _, a) in enumerate(_by_ref(canon, human))}
        r = {i: a for i, (op, _, a) in enumerate(_by_ref(canon, rec))}
        for i, c in enumerate(canon):
            true_err, det = h[i] != c, r[i] != c
            if true_err and det:
                tp += 1
                diag_ok += h[i] == r[i]
            elif det:
                fp += 1
            elif true_err:
                fn += 1
    p = tp / max(tp + fp, 1)
    rc = tp / max(tp + fn, 1)
    f1 = 2 * p * rc / max(p + rc, 1e-9)
    return {"precision": p, "recall": rc, "f1": f1, "diagnosis_acc": diag_ok / max(tp, 1)}


def mdd_binary(items):
    """Detection-only MDD for corpora that give a per-phone correct/wrong label but not the
    phone actually produced (speechocean762). items: list of (canonical, is_wrong_flags, recognized).
    A phone counts as detected when the recognizer's aligned phone differs from canonical."""
    tp = fp = fn = 0
    for canon, wrong, rec in items:
        r = [a for _, _, a in _by_ref(canon, rec)]
        for c, w, a in zip(canon, wrong, r):
            det = a != c
            tp += w and det
            fp += (not w) and det
            fn += w and not det
    p = tp / max(tp + fp, 1)
    rc = tp / max(tp + fn, 1)
    return {"precision": p, "recall": rc, "f1": 2 * p * rc / max(p + rc, 1e-9), "n_wrong": tp + fn}


def _by_ref(ref, hyp):
    """One entry per reference phone (insertions dropped), deletions as None."""
    return [(op, r, h) for op, r, h in edit_ops(ref, hyp) if op != "I"]


if __name__ == "__main__":
    assert per([(["TH", "IH", "NG", "K"], ["S", "IH", "NG", "K"])]) == 0.25
    m = mdd_prf([(["TH", "IH", "NG", "K"], ["S", "IH", "NG", "K"], ["S", "IH", "NG"])])
    assert m["precision"] == 0.5 and m["recall"] == 1.0 and m["diagnosis_acc"] == 1.0, m
    b = mdd_binary([(["TH", "IH", "NG", "K"], [True, False, False, False], ["S", "IH", "NG", "K"])])
    assert b["f1"] == 1.0, b
    print("metrics ok", m, b)
