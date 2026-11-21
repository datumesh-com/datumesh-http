"""USDA NASS winter and spring wheat condition (weekly, percent of acreage), WHEAT-FEEDS.md section 2. First copy: the
ESMIS Crop Progress report (fixed-width text; the winter table in the November reports, the spring table in the July
ones); second copy: the Quick Stats web-query CSV. "-" in a table is zero (the report says so); a class nobody rated
is zero; a withheld cell is absent. The national row is "18 States" (winter) or "6 States" (spring): NASS's national
estimate from the states it surveys. Not endorsed or certified by NASS."""
import datetime as dt
import re

import common
import nass
import relay
from common import DECIMAL, ShapeError, shape

KEY = "nass_condition"
KEYCOLS = ["state", "wheat_class", "condition"]
TITLE = re.compile(r"^(Winter|Spring) Wheat Condition - Selected States: Week Ending ([A-Za-z]+ \d{1,2}, \d{4})$")
CLASS = {"Winter": "winter", "Spring": "spring"}
COLUMNS = {"Very poor": "very_poor", "Poor": "poor", "Fair": "fair", "Good": "good", "Excellent": "excellent"}
NATIONAL = re.compile(r"^\d+ States$")  # "18 States", "6 States": NASS's national estimate
QS_ITEM = re.compile(r"^WHEAT, (WINTER|SPRING, \(EXCL DURUM\)) - CONDITION, MEASURED IN PCT (VERY POOR|POOR|FAIR|GOOD|EXCELLENT)$")
QS_CLASS = {"WINTER": "winter", "SPRING, (EXCL DURUM)": "spring"}
QS_COND = {"VERY POOR": "very_poor", "POOR": "poor", "FAIR": "fair", "GOOD": "good", "EXCELLENT": "excellent"}


def _put(out, key, value, what):
    shape(key not in out, f"Crop Progress: {what} has the same cell twice: {key}")
    out[key] = value


def parse(data: bytes) -> list:
    """The report's wheat condition tables (none in a month without one: []). A table without its national row, a
    state name not known, a column not known or a value not a number is a ShapeError."""
    lines = common.decode(data).splitlines()
    shape(any(l.strip() == "Crop Progress" for l in lines), "Crop Progress: not the Crop Progress report")
    out = {}
    codes = nass.state_codes()
    for i, l in enumerate(lines):
        m = TITLE.match(l.rstrip())
        if not m:
            continue
        cls = CLASS[m.group(1)]
        try:
            day = dt.datetime.strptime(m.group(2), "%B %d, %Y").date().isoformat()
        except ValueError as e:
            raise ShapeError(f"Crop Progress: the {cls} table's week ending {m.group(2)!r} is not a date") from e
        head = next((k for k in range(i + 1, min(i + 8, len(lines))) if re.match(r"^\s*State\s*:", lines[k])), None)
        shape(head is not None, f"Crop Progress: the {cls} table has no State header")
        cols = [c.strip() for c in lines[head].split(":")[1:]]
        shape(cols == list(COLUMNS), f"Crop Progress: the {cls} table's columns are {cols}")
        us, started = False, False
        for k in range(head + 1, len(lines)):
            row = lines[k]
            if nass.RULE.match(row):
                if started:
                    break
                continue  # the rule under the header
            rm = nass.ROW.match(row)
            if rm is None:
                continue
            started = True
            name, vals = rm.group(1).strip(), rm.group(2).split()
            if name in ("Previous week", "Previous year"):
                continue  # the other weeks' numbers, not this week's
            shape(len(vals) == len(COLUMNS), f"Crop Progress: {name!r} in the {cls} table has {len(vals)} values, not 5")
            if NATIONAL.match(name):
                code, us = "US", True
            else:
                code = codes.get(name)
                shape(code is not None, f"Crop Progress: unknown state name {name!r}")
            for cond, v in zip(COLUMNS.values(), vals):
                if v == "-":
                    v = "0"
                shape(DECIMAL.match(v), f"Crop Progress: {v!r} for {name} ({cls}, {cond}) is not a number")
                _put(out, (code, cls, cond, day), v, f"the {cls} table, {name}")
        shape(us, f"Crop Progress: the {cls} table has no national row (a truncated report?)")
    return [{"state": s, "wheat_class": c, "condition": k, "date": d, "value": v} for (s, c, k, d), v in out.items()]


def parse_qs(data: bytes) -> list:
    """The Quick Stats CSV: the winter and spring condition items (durum and the others are not relayed). Week ending
    dates and geographic levels are checked on every row; (D) and (S) are absent."""
    rows = common.csv_dicts(data, {"Year", "Week Ending", "Geo Level", "State", "Data Item", "Value"})
    out = {}
    for r in rows:
        shape(r["Geo Level"] in nass.GEO_LEVELS, f"Quick Stats: geographic level {r['Geo Level']!r} is not NATIONAL or STATE")
        nass.check_iso(r["Week Ending"], "Quick Stats week ending")
        m = QS_ITEM.match(r["Data Item"])
        if not m:
            continue
        v = r["Value"].strip()
        if v in ("(D)", "(S)"):
            continue
        shape(DECIMAL.match(v), f"Quick Stats: value {v!r} is not a number")
        _put(out, (nass.qs_state(r["State"]), QS_CLASS[m.group(1)], QS_COND[m.group(2)], r["Week Ending"]), v,
             "Quick Stats")
    shape(out, "Quick Stats: no winter or spring condition rows")
    return [{"state": s, "wheat_class": c, "condition": k, "date": d, "value": v} for (s, c, k, d), v in out.items()]


def _dictionary(rows):
    states = common.nass_states()
    return {
        "state": [{"value": s, "label": states[s]} for s in sorted({r["state"] for r in rows})],
        "wheat_class": [{"value": c, "label": {"winter": "winter wheat", "spring": "spring wheat (excluding durum)"}[c]}
                        for c in sorted({r["wheat_class"] for r in rows})],
        "condition": [{"value": k, "label": k.replace("_", " ")} for k in COLUMNS.values()],
    }


def _summary(sec, r, value):
    state = common.nass_states()[r["state"]]
    cls = {"winter": "winter", "spring": "spring"}[r["wheat_class"]]
    return (f"Share of the {cls} wheat acreage in {r['condition'].replace('_', ' ')} condition, {state}, week ending "
            f"{r['date']}: {value} percent (NASS Crop Progress){relay.tail(sec)}.")


TEXT = {
    "label": "USDA NASS winter and spring wheat condition (weekly)",
    "description": ("the percent of the winter or spring wheat acreage rated in each condition class (very poor, poor, "
                    "fair, good, excellent) in the week ending the given Sunday; US is NASS's national estimate from "
                    "the states it surveys (18 states for winter wheat, 6 for spring); a class nobody rated is zero; "
                    "a withheld value is absent; this product is not endorsed or certified by NASS (National "
                    "Agricultural Statistics Service, Crop Progress); percent of acreage, not USD"),
    "args": {"state": "a USPS state code, or US for the national estimate",
             "wheat_class": "winter or spring wheat (spring excludes durum)",
             "condition": "very_poor, poor, fair, good or excellent",
             "week_ending": "the Sunday the week ends (a date NASS reports)"},
    "dictionary": _dictionary,
    "summary": _summary,
}


def emit(rows, state, names, source, second_rows=None):
    return relay.emit(KEY, rows, state, names, source, keycols=KEYCOLS, per_key=False, text=TEXT,
                      second_rows=second_rows)


def conformance(rows, second_rows, names):
    return relay.conformance(KEY, rows, second_rows, names, KEYCOLS)


def run(names, *, fetch, now, state_dir, out_dir, publish=None, mode="daily"):
    return nass.run(KEY, names, fetch=fetch, now=now, state_dir=state_dir, out_dir=out_dir, publish=publish,
                    mode=mode, parse=parse, parse_qs=parse_qs, emit=emit, year_offset=0)


def main(argv=None):
    a = common.base_parser(("daily", "history"), host_check=common.wheat_host_arg).parse_args(argv)
    return common.finish(run(common.wheat_names(a.host), fetch=common.http_get, now=common.now_instant(),
                             state_dir=a.state_dir, out_dir=a.out_dir, mode=a.mode))


if __name__ == "__main__":
    raise SystemExit(main())
