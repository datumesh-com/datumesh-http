#!/usr/bin/env python3
"""mk.py <rows> <form: plain|chain> <outdir>: the books of a made-up company for the warm-up measurement (provisional).
Two years of rows (2025-01-01 .. 2026-12-30) between 13 accounts, two of them bank accounts. The form decides only how the daily
balance of an account is made: `plain` reads every row recorded under its id (a slice), `chain` reads the balance of the day before
and the rows recorded under their day. Everything above the balance (statement lines, revenue, expenses, profit, growth) is the same."""
import json, os, random, sys, datetime as D
rows, form, out = int(sys.argv[1]), sys.argv[2], sys.argv[3]
HOST = sys.argv[4] if len(sys.argv) > 4 else "local.invalid"  # the mesh publishes under its own host
os.makedirs(out, exist_ok=True)
random.seed(11)
L = HOST + "/"; ST = {"namespace": HOST, "process": f"https://{HOST}/classes/change"}
GBP = {"type": "number", "unit": "GBP"}; ONE = {"type": "number", "unit": "1"}
SK = {"type": "string", "valid": False}; DK = {"type": "date", "valid": False}
K = {"key_normalisation": "none", "type": "string"}
def sig(args, order, ret): return {"args": args, "order": order, "returns": ret}
def cls(name, keys, methods, extra=None):
    d = {"keys": {k: (v if isinstance(v, dict) else K) for k, v in keys.items()}, "order": list(keys), "steward": ST, "methods": methods}
    d.update(extra or {})
    return {"class": L + name, "descriptor": d}
acc_sig = lambda extra, ret: sig({"account": SK, **extra}, ["account", *extra], ret)
# accounts: code, caption, bank
ACC = [("1200", "bank", 1), ("1210", "bank", 1), ("1100", "debtors", 0), ("2100", "creditors", 0), ("4000", "sales", 0), ("4010", "sales", 0),
       ("5000", "cost-of-sales", 0), ("6000", "overheads", 0), ("6100", "overheads", 0), ("6200", "overheads", 0), ("6300", "overheads", 0),
       ("7000", "overheads", 0), ("3000", "capital", 0)]
codes = [a[0] for a in ACC]
BANK = ["1200", "1210"]
# rows: sale (bank or debtors <- sales), purchase (cost or overheads <- bank or creditors), transfer between the banks
def pick():
    r = random.random()
    if r < .40: return random.choice(BANK + ["1100"]), random.choice(["4000", "4010"])
    if r < .85: return random.choice(["5000", "6000", "6100", "6200", "6300", "7000"]), random.choice(BANK + ["2100"])
    return "1210", "1200"
days = [D.date(2025, 1, 1) + D.timedelta(i) for i in range(729)]  # to 2026-12-30
B = []
for i in range(rows):
    a, b = pick(); B.append((f"R{i+1:05}", random.choice(days).isoformat(), a, b, random.randrange(1000, 500000)))
num = lambda p: f"{p // 100}.{p % 100:02}".rstrip("0").rstrip(".")
v = lambda x, ty="string": {"type": ty, "value": x}
def cell(fn, args, val): return json.dumps({"cell": {"fn": L + fn, "args": args}, "value": val, "licence": "CC0-1.0", "summary": "Made-up books."})
CL = []; CE = []
if form == "plain":
    CL.append(cls("row", {"id": K}, {"account": {"stored": sig({"id": SK}, ["id"], "string")}, "other": {"stored": sig({"id": SK}, ["id"], "string")},
        "net": {"stored": sig({"id": SK}, ["id"], GBP)}, "date": {"stored": sig({"id": SK}, ["id"], "date")}}))
    R = lambda f: f"{L}row/{f}(id: *)"
    inr = f"map(filter({R('date')}, d -> d <= as_at), d -> 1)"
    bal = (f"sum({R('net')} * map(filter({R('account')}, a -> a = account), a -> 1) * {inr}) "
           f"- sum({R('net')} * map(filter({R('other')}, a -> a = account), a -> 1) * {inr})")
    for r, d, a, b, n in B:
        for f, y in (("account", v(a)), ("other", v(b)), ("net", v(num(n), "number")), ("date", v(d, "date"))): CE.append(cell("row/" + f, {"id": v(r)}, y))
    balm = {"bal": {"formula": bal, "signature": acc_sig({"as_at": DK}, GBP)}}
else:  # chain and chainm
    kd = sig({"id": SK, "day": DK}, ["id", "day"], "string")
    CL.append(cls("mv", {"id": K, "day": {"type": "date"}}, {"account": {"stored": kd}, "other": {"stored": kd},
        "net": {"stored": sig({"id": SK, "day": DK}, ["id", "day"], GBP)}}))
    M = lambda f: f"{L}mv/{f}(id: *, day: day)"
    mvt = (f"sum({M('net')} * map(filter({M('account')}, a -> a = account), a -> 1)) "
           f"- sum({M('net')} * map(filter({M('other')}, a -> a = account), a -> 1))")
    for r, d, a, b, n in B:
        for f, y in (("account", v(a)), ("other", v(b)), ("net", v(num(n), "number"))): CE.append(cell("mv/" + f, {"id": v(r), "day": v(d, "date")}, y))
    balm = {"movement": {"formula": mvt, "signature": acc_sig({"day": DK}, GBP)},
            "bal": {"formula": f"if as_at < 2025-01-01 then 0 else {L}acc/bal(account: account, as_at: as_at - 1) + {L}acc/movement(account: account, day: as_at)",
                    "signature": acc_sig({"as_at": DK}, GBP)}}
if form == "chainm":
    # month ends chained by the month's movement over the rows recorded under their day (the third form)
    rng = "[month_start(month_of(month_end)) .. month_end]"
    Mm = lambda f: f"{L}mv/{f}(id: *, day: {rng})"
    mm = (f"sum({Mm('net')} * map(filter({Mm('account')}, a -> a = account), a -> 1)) "
          f"- sum({Mm('net')} * map(filter({Mm('other')}, a -> a = account), a -> 1))")
    balm["mmov"] = {"formula": mm, "signature": acc_sig({"month_end": DK}, GBP)}
    balm["mbal"] = {"formula": f"if month_end < 2025-01-01 then 0 else {L}acc/mbal(account: account, month_end: month_start(month_of(month_end)) - 1) + {L}acc/mmov(account: account, month_end: month_end)",
                    "signature": acc_sig({"month_end": DK}, GBP)}
balm["lowest"] = {"formula": f"min({L}acc/bal(account: account, as_at: [from .. to]))", "signature": acc_sig({"from": DK, "to": DK}, GBP)}
for f, ret in (("caption", "string"), ("bank", "string")):
    balm[f] = {"stored": acc_sig({}, ret)}
CL.append(cls("acc", {"account": K}, balm, {"extent": {"objects_from": ["caption"]}}))
for c, cap, bank in ACC:
    CE.append(cell("acc/caption", {"account": v(c)}, v(cap))); CE.append(cell("acc/bank", {"account": v(c)}, v("1" if bank else "0")))
sigc = lambda extra, ret: sig({"caption": SK, **extra}, ["caption", *extra], ret)
tot = (f"sum({L}acc/mbal(account: *, month_end: as_at)" if form == "chainm" else f"sum({L}acc/bal(account: *, as_at: as_at)") + f" * map(filter({L}acc/caption(account: *), c -> c = caption), c -> 1))"
CL.append(cls("cap", {"caption": K}, {"total": {"formula": tot, "signature": sigc({"as_at": DK}, GBP)}}))
cs = lambda extra, ret: sig({"company": SK, **extra}, ["company", *extra], ret)
T = lambda cap: f'{L}cap/total(caption: "{cap}", as_at: {{d}})'
rev = lambda d: "-" + T("sales").format(d=d); cost = lambda d: T("cost-of-sales").format(d=d); ovh = lambda d: T("overheads").format(d=d)
meas = {"revenue": rev, "expenses": lambda d: f"{cost(d)} + {ovh(d)}", "profit": lambda d: f"({rev(d)}) - ({cost(d)}) - ({ovh(d)})"}
pm = lambda d: f"end_of_month(add_months({d}, -1))"; py = lambda d: f"end_of_month(add_months({d}, -12))"
cm = {}
for n, f in meas.items():
    now = lambda d: f"(({f(d)}) - ({f(pm(d))}))"
    cm[f"{n}_growth_prev"] = {"formula": f"if {now(pm('as_at'))} = 0 then 0 else ({now('as_at')} - {now(pm('as_at'))}) / {now(pm('as_at'))}", "signature": cs({"as_at": DK}, ONE)}
    cm[f"{n}_growth_year"] = {"formula": f"if {now(py('as_at'))} = 0 then 0 else ({now('as_at')} - {now(py('as_at'))}) / {now(py('as_at'))}", "signature": cs({"as_at": DK}, ONE)}
    cm[n] = {"formula": f(" as_at") if False else f("as_at"), "signature": cs({"as_at": DK}, GBP)}
cm["name"] = {"stored": cs({}, "string")}
CL.append(cls("co", {"company": K}, cm))
CE.append(cell("co/name", {"company": v("harbour")}, v("Harbour Lane Ltd")))
open(f"{out}/classes.jsonl", "w").write("\n".join(json.dumps(c) for c in CL) + "\n")
open(f"{out}/cells.jsonl", "w").write("\n".join(CE) + "\n")
# the row to recode in the middle of the first year (a row dated in July 2025) and its new account
mid = next(r for r in B if r[1].startswith("2025-07"))
json.dump({"id": mid[0], "day": mid[1], "old": mid[2], "new": "6300" if mid[2] != "6300" else "6200"}, open(f"{out}/recode.json", "w"))
print(rows, form, len(CL), "classes", len(CE), "cells; recode", mid[0], mid[1], mid[2])
