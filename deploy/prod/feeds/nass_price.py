"""USDA NASS wheat price received (monthly, US dollars per bushel), WHEAT-FEEDS.md section 2. First copy: the ESMIS
Agricultural Prices report (fixed-width text); second copy: the Quick Stats web-query CSV of the same series. The
parsers split the report by position (the monthly table's year columns are 12 characters wide); the state tables
are read by token, every token a number or (D)/(S). Not endorsed or certified by NASS."""
import datetime as dt
import re
from decimal import Decimal

import common
import nass
import relay
from common import ShapeError, decimal_text, is_number, shape

KEY = "nass_price"
KEYCOLS = ["state", "wheat_class"]
MONTHLY = re.compile(r"^Prices Received for All Wheat, Corn, and Soybeans by Month - United States: (\d{4}) with Comparisons$")
STATE_TABLE = re.compile(r"^Prices Received for (.+?) - States and United States: ([A-Za-z]+ \d{4})$")
TABLE_CLASS = {"All Wheat": "all", "Winter Wheat": "winter", "Durum Wheat": "durum", "Spring Wheat": "spring"}
MONTH_NAMES = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
               "November", "December"]
MONTH_ROW = re.compile(r"^([A-Za-z]+) \.+:")
QS_ITEMS = {
    "WHEAT - PRICE RECEIVED, MEASURED IN $ / BU": "all",
    "WHEAT, WINTER - PRICE RECEIVED, MEASURED IN $ / BU": "winter",
    "WHEAT, SPRING, (EXCL DURUM) - PRICE RECEIVED, MEASURED IN $ / BU": "spring",
    "WHEAT, SPRING, DURUM - PRICE RECEIVED, MEASURED IN $ / BU": "durum",
}
CLASS_LABEL = {"all": "all wheat", "winter": "winter wheat", "spring": "spring wheat (excluding durum)",
               "durum": "durum wheat"}


def _put(out, key, value, what):
    """One value per (state, class, month): the same number in two tables is one cell; two numbers are refused."""
    if key in out:
        shape(Decimal(out[key]) == Decimal(value), f"ESMIS prices: {what} has two values, {out[key]} and {value}")
        return
    out[key] = value


def parse(data: bytes) -> list:
    """The report's wheat tables: the national all-wheat price of each month of the three years of the monthly table,
    and the four state tables (all, winter, durum, spring wheat) for the three months each names. Blank, (D) and (S)
    cells are absent."""
    lines = common.decode(data).splitlines()
    shape(any(l.strip() == "Agricultural Prices" for l in lines), "ESMIS prices: not the Agricultural Prices report")
    out = {}
    codes = nass.state_codes()
    # the monthly table: All wheat is the first three columns (2024, 2025, 2026 for a 2026 report)
    starts = [i for i, l in enumerate(lines) if MONTHLY.match(l)]
    shape(len(starts) == 1, "ESMIS prices: no monthly table of all wheat")
    i0 = starts[0]
    year = int(MONTHLY.match(lines[i0]).group(1))
    head = [l for l in lines[i0 + 1:i0 + 12] if "All wheat" in l]
    shape(head, "ESMIS prices: the monthly table has no All wheat column")
    years_line = [l for l in lines[i0 + 1:i0 + 12] if len(re.findall(r"\d{4}", l)) >= 3]
    shape(years_line and [int(y) for y in re.findall(r"\d{4}", years_line[0])[:3]] == [year - 2, year - 1, year],
          "ESMIS prices: the monthly table's years are not the three years of the title")
    months = 0
    for l in lines[i0 + 1:]:
        if l.startswith("Prices Received"):
            break
        m = MONTH_ROW.match(l)
        if not m:
            continue
        shape(m.group(1) in MONTH_NAMES, f"ESMIS prices: unknown month row {m.group(1)!r}")
        mo = MONTH_NAMES.index(m.group(1)) + 1
        padded = l.ljust(13 + 12 * 3)
        for j in range(3):
            cell = padded[13 + 12 * j:25 + 12 * j].strip()
            if cell == "":
                continue
            shape(is_number(cell), f"ESMIS prices: {cell!r} in the {m.group(1)} row is not a number")
            _put(out, ("US", "all", dt.date(year - 2 + j, mo, 1).isoformat()), cell, "the monthly table")
        months += 1
    shape(months == 12, f"ESMIS prices: the monthly table has {months} month rows, not 12")
    # the state tables
    seen_classes = set()
    for i, l in enumerate(lines):
        m = STATE_TABLE.match(l.rstrip())
        if not m or i + 1 >= len(lines) or lines[i + 1].strip() != "with Comparisons":
            continue
        cls = TABLE_CLASS.get(m.group(1))
        if cls is None:
            continue  # Oats and the rest: not wheat
        seen_classes.add(cls)
        shape(i + 3 < len(lines) and nass.RULE.match(lines[i + 2]), f"ESMIS prices: {l!r} has no rule under it")
        header = lines[i + 3]
        shape(re.match(r"^\s*State\s*:", header), f"ESMIS prices: the {cls} table has no State header")
        cols = [c.strip() for c in header.split(":")[1:]]
        try:
            dates = [dt.datetime.strptime(c, "%B %Y").date().replace(day=1).isoformat() for c in cols]
        except ValueError as e:
            raise ShapeError(f"ESMIS prices: the {cls} table's months are {cols}") from e
        shape(len(dates) == 3, f"ESMIS prices: the {cls} table has {len(dates)} month columns")
        us = False
        started = False
        for k in range(i + 4, len(lines)):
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
            shape(len(vals) == 3, f"ESMIS prices: {name!r} in the {cls} table has {len(vals)} values, not 3")
            if name == "United States":
                us = True
            code = codes.get(name)
            shape(code is not None, f"ESMIS prices: unknown state name {name!r}")
            for day, v in zip(dates, vals):
                if v in ("(D)", "(S)"):
                    continue
                shape(is_number(v), f"ESMIS prices: {v!r} for {name} ({cls}, {day}) is not a number")
                _put(out, (code, cls, day), v, f"the {cls} table, {name}")
        shape(us, f"ESMIS prices: the {cls} table has no United States row (a truncated report?)")
    shape(seen_classes == set(TABLE_CLASS.values()),
          f"ESMIS prices: wheat tables found {sorted(seen_classes)}, not all four")
    rows = [{"state": s, "wheat_class": c, "date": d, "value": v} for (s, c, d), v in out.items()]
    return rows


def parse_qs(data: bytes) -> list:
    """The Quick Stats CSV (the second copy; the first copy of a history run): the four wheat price items; (D) and (S)
    are absent. Every row's geographic level and period are checked; only the price items are read."""
    rows = common.csv_dicts(data, {"Year", "Period", "Geo Level", "State", "Data Item", "Value"})
    out = {}
    for r in rows:
        shape(r["Geo Level"] in nass.GEO_LEVELS, f"Quick Stats: geographic level {r['Geo Level']!r} is not NATIONAL or STATE")
        shape(r["Period"] in nass.MONTHS, f"Quick Stats: period {r['Period']!r} is not a month")
        cls = QS_ITEMS.get(r["Data Item"])
        if cls is None:
            continue
        v = r["Value"].strip()
        if v in ("(D)", "(S)"):
            continue
        shape(is_number(v), f"Quick Stats: value {v!r} is not a number")
        shape(r["Year"].isdigit(), f"Quick Stats: year {r['Year']!r}")
        day = f"{int(r['Year']):04d}-{nass.MONTHS[r['Period']]:02d}-01"
        _put(out, (nass.qs_state(r["State"]), cls, day), v, "Quick Stats")
    shape(out, "Quick Stats: no wheat price rows")
    return [{"state": s, "wheat_class": c, "date": d, "value": v} for (s, c, d), v in out.items()]


def _dictionary(rows):
    states = common.nass_states()
    return {
        "state": [{"value": s, "label": states[s]} for s in sorted({r["state"] for r in rows})],
        "wheat_class": [{"value": c, "label": CLASS_LABEL[c]} for c in ["all", "winter", "spring", "durum"]],
    }


def _summary(sec, r, value):
    state = common.nass_states()[r["state"]]
    return (f"Wheat price received by farmers, {CLASS_LABEL[r['wheat_class']]}, {state}, for the month starting "
            f"{r['date']}: {value} US dollars per bushel (NASS monthly price){relay.tail(sec)}.")


TEXT = {
    "label": "USDA NASS wheat price received (monthly)",
    "description": ("the average price farmers received for wheat in the month, in US dollars per bushel (the unit is "
                    "USD because units.md has no per-bushel unit), for the state and the wheat class (all wheat, "
                    "winter, spring other than durum, durum); the month is the first day of the month priced; "
                    "US is the national estimate; absent cells were withheld (D) or too few reports (S); this "
                    "product is not endorsed or certified by NASS (National Agricultural Statistics Service, "
                    "Agricultural Prices)"),
    "args": {"state": "a USPS state code, or US for the national price",
             "wheat_class": "all, winter, spring (excluding durum) or durum wheat",
             "month": "the first day of the month the price is for"},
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
                    mode=mode, parse=parse, parse_qs=parse_qs, emit=emit, year_offset=2)


def main(argv=None):
    a = common.base_parser(("daily", "history"), host_check=common.wheat_host_arg).parse_args(argv)
    return common.finish(run(common.wheat_names(a.host), fetch=common.http_get, now=common.now_instant(),
                             state_dir=a.state_dir, out_dir=a.out_dir, mode=a.mode))


if __name__ == "__main__":
    raise SystemExit(main())
