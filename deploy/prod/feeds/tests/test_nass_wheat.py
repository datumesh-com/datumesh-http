"""The two NASS wheat feeds (nass_price: price received, monthly; nass_condition: crop condition, weekly), written before
the scripts. Design: ../WHEAT-FEEDS.md. Written to fail until nass_price.py, nass_condition.py, wheat_names.toml and
common.wheat_names exist; every expectation was checked against the real fixtures (../fixtures/wheat/SOURCES.md)."""
import json
import pathlib
import re
import urllib.error
from decimal import Decimal

import pytest

import common
import nass_condition
import nass_price
import register as reg
from common import ConformanceError, ShapeError
from conftest import PRODUCTION, REHEARSAL
from helpers import (DNS, HEX64, INSTANT, NAME, call_text, canon, check_order, check_source_object, check_summary,
                     host_of, sha256, split_lines)
from wheat_specs import (DATASET_NAMES, MUTATIONS, QS_ABSENT, QS_DISAGREE, QS_MUTATIONS, QS_PRESENT, QUOTES, SPECS,
                         WheatFetcher, esmis_url, qs_change, rep, rowkey, wfixture)

MODS = {"nass_price": nass_price, "nass_condition": nass_condition}
NOW = "2026-11-21T12:00:00.000000Z"
REG_METHODS = ["name", "status", "licence_page", "licence_hash", "licence_clauses", "retrieved"]
FROM_YEAR = {"nass_price": 2024, "nass_condition": 2026}  # the second copy asks from this year (now.year - 2; now.year)


@pytest.fixture(scope="session")
def wnames():
    return common.wheat_names(REHEARSAL)


def dirs(tmp_path):
    s, o = tmp_path / "state", tmp_path / "out"
    s.mkdir(), o.mkdir()
    return s, o


def read(path):
    return [json.loads(l) for l in pathlib.Path(path).read_text(encoding="utf-8").splitlines()]


def first_rows(key):
    return MODS[key].parse(wfixture(SPECS[key]["first"][0][0]))


def qs_rows(key):
    return MODS[key].parse_qs(wfixture(SPECS[key]["csv"]))


def src_of(key, names):
    spec = SPECS[key]
    data = wfixture(spec["first"][0][0])
    return {"url": esmis_url(spec), "retrieved": NOW, "sha256": sha256(data)}


def argnames(key):
    return SPECS[key]["keycols"] + [SPECS[key]["date_arg"]]


def reg_class(names):
    return f"{names['register']['namespace']}/{names['register']['class']}"


# ---- names, host rule ---------------------------------------------------------------------------------------------

@pytest.mark.parametrize("key", MODS)
def test_the_table_says_what_the_design_says(wnames, key):
    sec, spec = wnames[key], SPECS[key]
    ns = f"{REHEARSAL}/relay/{spec['domain']}"
    assert sec["namespace"] == ns and sec["function"] == spec["function"] and NAME.match(spec["function"])
    parts = ns.split("/")
    assert DNS.match(parts[0]) and parts[1] == "relay" and DNS.match(parts[2])
    assert sec["keys"] == spec["keycols"] and sec["date_arg"] == spec["date_arg"]
    assert all(NAME.match(a) for a in argnames(key)) and "class" not in argnames(key), "no argument is named for a keyword"
    assert sec["unit"] == spec["unit"]
    assert sec["source_name"] == spec["domain"] and sec["register_source"] == spec["domain"]
    assert sec["register_code"] == spec["register_code"]
    assert sec["takeover"] == f"https://{REHEARSAL}/takeover/{spec['domain']}" and len(sec["takeover"]) <= 512
    # the spec-0.6.2 form, and the terms URL alone for meshes before 0.6.2
    assert sec["licence"] == "public:" + spec["terms"] and sec["licence_fallback"] == spec["terms"]
    assert sec["listing_url"].startswith("https://esmis.nal.usda.gov/publication/")
    assert re.search(sec["release_pattern"], f'href="{SPECS[key]["release_href"]}"')
    assert sec["second_url"].startswith("https://quickstats.nass.usda.gov/results?") and "{from_year}" in sec["second_url"]
    assert sec["second_csv_url"] == "https://quickstats.nass.usda.gov/data/spreadsheet/{uuid}.csv"
    assert isinstance(sec["history_from_year"], int) and sec["history_from_year"] < 2026
    assert not [x for x in re.findall(r"\{host\}", json.dumps(sec))], "{host} is spelled out for the host"


def test_the_states_are_a_table_of_names(wnames):
    st = wnames["nass_states"]
    assert st["US"] == "United States" and st["KS"] == "Kansas" and st["ND"] == "North Dakota"
    assert len(st) == 51 and all(re.match(r"^[A-Z]{2}$", k) for k in st)


def test_wheat_names_refuse_production_and_unknown_hosts():
    with pytest.raises(common.NotForProduction):
        common.wheat_names(PRODUCTION)
    for bad in ["", "DATUMESH.COM", "datumesh.com.", "example.com", None]:
        with pytest.raises(common.UnknownHost):
            common.wheat_names(bad)


def test_no_wheat_name_is_in_the_shared_table_for_any_host():
    for host in (REHEARSAL, PRODUCTION):
        shared = common.names(host)
        assert not {"nass_price", "nass_condition", "eia_diesel", "nass_states"} & set(shared)
        codes = {d["code"] for d in shared["register"]["datasets"]}
        assert not codes & {"wheat_price_received", "wheat_condition", "diesel_retail_price"}


@pytest.mark.parametrize("key", MODS)
def test_the_cli_refuses_production_before_any_fetch(key, tmp_path, monkeypatch, capsys):
    def boom(*a, **k):
        raise AssertionError("a fetch before the host was checked")
    monkeypatch.setattr(common, "http_get", boom)
    s, o = dirs(tmp_path)
    with pytest.raises(SystemExit) as e:
        MODS[key].main(["--host", PRODUCTION, "--state-dir", str(s), "--out-dir", str(o)])
    assert e.value.code == 2
    err = capsys.readouterr().err
    assert PRODUCTION in err and "rehearsal" in err
    assert list(s.iterdir()) == [] and list(o.iterdir()) == []


@pytest.mark.parametrize("key", MODS)
def test_the_cli_has_no_default_host(key, tmp_path):
    s, o = dirs(tmp_path)
    for argv in (["--state-dir", str(s), "--out-dir", str(o)],
                 ["--host", "example.com", "--state-dir", str(s), "--out-dir", str(o)]):
        with pytest.raises(SystemExit) as e:
            MODS[key].main(argv)
        assert e.value.code == 2
    assert list(s.iterdir()) == [] and list(o.iterdir()) == []


# ---- the report parsers (first copy) -------------------------------------------------------------------------------

@pytest.mark.parametrize("key", MODS)
def test_parse_exact_decimals_absent_stays_absent(key):
    spec = SPECS[key]
    rows = first_rows(key)
    assert len(rows) == spec["nrows"]
    by = {rowkey(spec, r): r for r in rows}
    assert len(by) == len(rows), "one row per key and date"
    for k, v in spec["present"].items():
        assert by[k]["value"] == v, (k, by[k]["value"], v)  # as published: a trailing zero stays, "-" is the zero it says it is
    for k in spec["absent"]:
        assert k not in by
    for r in rows:
        assert set(r) == {"date", "value", *spec["keycols"]}
        assert re.match(r"^\d{4}-\d\d-\d\d$", r["date"]) and re.match(r"^-?\d+(\.\d+)?$", r["value"])


def test_price_months_are_first_days_and_every_class_and_state_is_known():
    rows = first_rows("nass_price")
    assert all(r["date"].endswith("-01") for r in rows)
    assert {r["wheat_class"] for r in rows} == {"all", "winter", "spring", "durum"}
    assert {r["state"] for r in rows} == {"US", "CO", "ID", "IL", "IN", "KS", "MI", "MN", "MO", "MT", "NC", "ND", "NE",
                                          "OH", "OK", "PA", "SD", "TX", "WA"}
    us = sorted(r["date"] for r in rows if (r["state"], r["wheat_class"]) == ("US", "all"))
    assert us[0] == "2024-01-01" and us[-1] == "2026-09-01" and len(us) == 33, "the monthly table has three years"
    # the national all-wheat price of a month is in the monthly table and again in the state table: the same number once
    assert sum(1 for r in rows if (r["state"], r["wheat_class"], r["date"]) == ("US", "all", "2026-09-01")) == 1


def test_condition_week_state_and_national_rows():
    winter, spring = first_rows("nass_condition"), nass_condition.parse(wfixture("esmis_prog2926.txt"))
    assert {r["date"] for r in winter} == {"2026-11-15"} and {r["wheat_class"] for r in winter} == {"winter"}
    assert {r["date"] for r in spring} == {"2026-07-19"} and {r["wheat_class"] for r in spring} == {"spring"}
    assert len(winter) == 19 * 5 and len(spring) == 7 * 5
    assert {r["state"] for r in spring} == {"US", "ID", "MN", "MT", "ND", "SD", "WA"}, "6 States is the national row"
    assert {r["condition"] for r in winter} == {"very_poor", "poor", "fair", "good", "excellent"}
    # the report's "Previous week" and "Previous year" rows are other weeks' numbers: not rows of this week
    assert len({(r["state"], r["condition"]) for r in winter}) == len(winter)
    by = {(r["state"], r["condition"]): int(r["value"]) for r in winter}
    for st in {r["state"] for r in winter}:
        assert 98 <= sum(v for (s, _), v in by.items() if s == st) <= 102, st  # percents of one acreage


def test_a_report_without_a_wheat_condition_table_has_no_rows():
    data = wfixture("esmis_prog4626.txt")
    assert nass_condition.parse(data.replace(b"Winter Wheat Condition -", b"Winter Wheat Conditionz -")) == []


@pytest.mark.parametrize("key", MODS)
def test_report_parser_refuses_a_changed_shape(key):
    data = wfixture(SPECS[key]["first"][0][0])
    for mutate in MUTATIONS[key]:
        bad = mutate(data)
        assert bad != data
        with pytest.raises(ShapeError) as e:
            MODS[key].parse(bad)
        assert str(e.value), "a clear message"


# ---- the Quick Stats web CSV (second copy; first copy of a history run) ---------------------------------------------

@pytest.mark.parametrize("key", MODS)
def test_quick_stats_csv_rows(key):
    spec = SPECS[key]
    rows = qs_rows(key)
    assert len(rows) == spec["qs_nrows"]
    by = {rowkey(spec, r): r["value"] for r in rows}
    assert len(by) == len(rows)
    for k, v in QS_PRESENT[key].items():
        assert by[k] == v, (k, by[k], v)
    for k in QS_ABSENT[key]:
        assert k not in by  # (D) and (S) are withheld cells, not zeros
    for r in rows:
        assert set(r) == {"date", "value", *spec["keycols"]} and re.match(r"^-?\d+(\.\d+)?$", r["value"])
    if key == "nass_price":
        # the fixture also holds parity, white wheat and hard red wheat rows, and ranks of other classes: not relayed
        assert {r["wheat_class"] for r in rows} == {"all", "winter", "spring", "durum"}
    else:
        assert {r["wheat_class"] for r in rows} == {"winter", "spring"}  # durum condition rows are not relayed


@pytest.mark.parametrize("key", MODS)
def test_quick_stats_csv_refuses_a_changed_shape(key):
    data = wfixture(SPECS[key]["csv"])
    for mutate in QS_MUTATIONS[key]:
        bad = mutate(data)
        assert bad != data
        with pytest.raises(ShapeError) as e:
            MODS[key].parse_qs(bad)
        assert str(e.value)


@pytest.mark.parametrize("key", MODS)
def test_the_two_copies_agree_on_the_fixtures(key):
    spec = SPECS[key]
    a = {rowkey(spec, r): r["value"] for r in first_rows(key)}
    if key == "nass_condition":
        a.update({rowkey(spec, r): r["value"] for r in MODS[key].parse(wfixture("esmis_prog2926.txt"))})
    b = {rowkey(spec, r): r["value"] for r in qs_rows(key)}
    assert set(a) <= set(b)
    assert all(Decimal(a[k]) == Decimal(b[k]) for k in a)  # 6.30 and 6.3, "-" and 0, the same numbers
    if key == "nass_price":
        assert set(a) == set(b)


# ---- emit: first run, second run ------------------------------------------------------------------------------------

@pytest.mark.parametrize("key", MODS)
def test_first_run_lines(key, wnames):
    mod, spec, sec = MODS[key], SPECS[key], wnames[key]
    rows = first_rows(key)
    src = src_of(key, wnames)
    lines, state = mod.emit(rows, {}, wnames, src)
    check_order(lines)
    fns, cats, cells, tests = split_lines(lines)
    fq = f"{sec['namespace']}/{sec['function']}"
    names_ = argnames(key)
    assert len(fns) == 1 and fns[0]["function"] == fq and not tests
    sig = fns[0]["signature"]
    assert sig["order"] == names_ and set(sig["args"]) == set(names_)
    for a in spec["keycols"]:
        assert sig["args"][a] == {"type": "string", "valid": False}
    assert sig["args"][spec["date_arg"]] == {"type": "date", "valid": True}
    assert sig["returns"] == {"type": "number", "unit": spec["unit"]}
    assert "bound" not in fns[0], "rule A: the run's clock decides"

    assert len(cells) == len(rows)
    for r, c in zip(rows, cells):
        assert set(c) == {"cell", "value", "licence", "summary", "source"}, "no tx/asof: rule A"
        assert c["cell"]["fn"] == fq
        want = {a: {"type": "string", "value": r[a]} for a in spec["keycols"]}
        want[spec["date_arg"]] = {"type": "date", "value": r["date"]}
        assert c["cell"]["args"] == want
        assert c["value"] == {"type": "number", "value": canon(r["value"])}  # 6.30 -> 6.3, "-" was read as 0
        assert c["licence"] == "public:" + spec["terms"]
        check_summary(c["summary"])
        for must in (sec["source_name"], "relayed by", "datumesh.com", sec["takeover"], canon(r["value"]), r["date"],
                     *spec["summary_words"]):
            assert must in c["summary"], must
        check_source_object(c["source"], host_of(sec["namespace"]), name=sec["source_name"], url=src["url"],
                            sha=src["sha256"], takeover=sec["takeover"], retrieved=NOW)
    assert json.loads(json.dumps(state)) == state and state != {}


@pytest.mark.parametrize("key", MODS)
def test_catalogue_line(key, wnames):
    mod, spec, sec = MODS[key], SPECS[key], wnames[key]
    rows = first_rows(key)
    lines, _ = mod.emit(rows, {}, wnames, src_of(key, wnames))
    _, cats, _, _ = split_lines(lines)
    fq = f"{sec['namespace']}/{sec['function']}"
    assert len(cats) == 1
    c = cats[0]
    assert set(c) == {"catalog", "kind", "label", "description", "args", "examples", "dictionary"}
    assert c["catalog"] == fq and c["kind"] == "function"
    assert c["label"] and len(c["label"].encode()) <= 120
    assert 0 < len(c["description"].encode()) <= 1024
    for must in (sec["source_name"], "datumesh.com", *spec["description_words"]):
        assert must in c["description"], must
    names_ = argnames(key)
    assert set(c["args"]) == set(names_) and all(isinstance(t, str) and t for t in c["args"].values())
    by = {rowkey(spec, r): r for r in rows}
    assert len(c["examples"]) >= 2
    for ex in c["examples"]:
        assert set(ex) == {"call", "expected"}
        m = re.match(r"^(.+?)\((.*)\)$", ex["call"])
        assert m and m.group(1) == fq
        vals = {a: (s or d) for a, s, d in re.findall(r'(\w+): (?:"([^"]*)"|(\d{4}-\d\d-\d\d))', m.group(2))}
        assert list(vals) == names_
        r = by[tuple(vals[a] for a in names_)]
        assert ex["expected"] == {"type": "number", "value": canon(r["value"])}
        assert ex["call"] == call_text(fq, names_, vals)
    assert set(c["dictionary"]) == set(spec["keycols"])
    for k, entries in c["dictionary"].items():
        assert all(set(e) >= {"value", "label"} and e["label"] for e in entries)
        have = {e["value"]: e["label"] for e in entries}
        assert len(have) == len(entries) and {r[k] for r in rows} <= set(have)
        for v, label in spec["dictionary"][k].items():
            assert have[v] == label
        if spec["dictionary_complete"] and k in spec["dictionary_complete"]:
            assert set(have) == set(spec["dictionary_complete"][k])


@pytest.mark.parametrize("key", MODS)
def test_second_run_emits_nothing_new(key, wnames):
    mod = MODS[key]
    rows, src = first_rows(key), src_of(key, wnames)
    first, state = mod.emit(rows, {}, wnames, src)
    state = json.loads(json.dumps(state))  # through the state file
    again, state2 = mod.emit(rows, state, wnames, src)
    assert again == [] and state2 == state


def test_only_months_after_the_state_are_emitted(wnames):
    mod, spec = nass_price, SPECS["nass_price"]
    rows, src = first_rows("nass_price"), src_of("nass_price", wnames)
    cut = "2025-12-01"
    old, state = mod.emit([r for r in rows if r["date"] <= cut], {}, wnames, src)
    new, state2 = mod.emit(rows, json.loads(json.dumps(state)), wnames, src)
    fns, cats, cells, tests = split_lines(new)
    assert not fns and not cats and not tests, "the catalogue lines come once"
    expect = [r for r in rows if r["date"] > cut]
    assert {rowkey(spec, r) for r in expect} == {
        tuple(c["cell"]["args"][a]["value"] for a in argnames("nass_price")) for c in cells}
    assert len(split_lines(old)[2]) + len(cells) == len(rows)
    assert mod.emit(rows, state2, wnames, src)[0] == []


# ---- conformance ---------------------------------------------------------------------------------------------------

@pytest.mark.parametrize("key", MODS)
def test_conformance_is_a_test_per_pair_and_a_disagreement_is_refused(key, wnames):
    mod, spec, sec = MODS[key], SPECS[key], wnames[key]
    rows, second = first_rows(key), qs_rows(key)
    tests = mod.conformance(rows, second, wnames)
    fq = f"{sec['namespace']}/{sec['function']}"
    assert len(tests) == spec["nrows"], "every row of the report is also in the Quick Stats copy"
    sv = {rowkey(spec, r): r["value"] for r in second}
    names_ = argnames(key)
    for r, t in zip(rows, tests):
        k = rowkey(spec, r)
        assert t == {"test": fq, "call": call_text(fq, names_, dict(zip(names_, k))),
                     "expect": {"type": "number", "value": canon(sv[k])}}
    # keys only one copy has are ignored
    assert len(mod.conformance(rows, second[1:], wnames)) >= len(tests) - 1
    assert mod.conformance(rows + [dict(rows[0], date="2000-01-01")], second, wnames) == tests
    # a disagreement as numbers is refused, whichever copy is changed
    bad = [dict(r) for r in second]
    hit = next(r for r in bad if rowkey(spec, r) == rowkey(spec, rows[0]))
    hit["value"] = str(Decimal(hit["value"]) + 1)
    with pytest.raises(ConformanceError) as e:
        mod.conformance(rows, bad, wnames)
    assert fq in str(e.value)


# ---- run -----------------------------------------------------------------------------------------------------------

@pytest.mark.parametrize("key", MODS)
def test_run_writes_one_file_then_nothing(key, wnames, tmp_path, capsys):
    mod, spec, sec = MODS[key], SPECS[key], wnames[key]
    s, o = dirs(tmp_path)
    f = WheatFetcher(wnames, key)
    path = mod.run(wnames, fetch=f, now=NOW, state_dir=s, out_dir=o)
    assert path is not None and pathlib.Path(path).parent == o and pathlib.Path(path).exists()
    lines = read(path)
    check_order(lines)
    fq = f"{sec['namespace']}/{sec['function']}"
    cells = [l for l in lines if "cell" in l and l["cell"]["fn"] == fq]
    tests = [l for l in lines if "test" in l]
    assert len(cells) == spec["nrows"] and len(tests) == spec["ntests"]
    assert {t["test"] for t in tests} == {fq}
    assert all(c["source"]["retrieved"] == NOW and c["source"]["url"] == esmis_url(spec) for c in cells)
    assert all(u.startswith("https://") for u in f.urls)
    # the newest report is found on the ESMIS listing page, then fetched; the second copy comes after it
    assert f.urls[0] == sec["listing_url"] and f.urls[1] == esmis_url(spec)
    results = sec["second_url"].format(from_year=FROM_YEAR[key])
    csv_url = sec["second_csv_url"].format(uuid=spec["uuid"])
    assert f.urls[2:] == [results, csv_url]
    st = json.loads((s / f"{key}.json").read_text())
    assert "last_date" in st and st["tested"], "the high-water mark of the tested keys is kept"
    err = capsys.readouterr().err
    assert re.search(rf"{key}: \d+ cells, {spec['ntests']} tests written; second copy: {spec['ntests']} pairs compared", err)
    n = len(list(o.iterdir()))
    again = mod.run(wnames, fetch=f, now=NOW, state_dir=s, out_dir=o)
    assert again is None and len(list(o.iterdir())) == n  # a second run emits nothing new
    assert json.loads((s / f"{key}.json").read_text()) == st


@pytest.mark.parametrize("key", MODS)
def test_run_refuses_a_changed_report_and_leaves_nothing(key, wnames, tmp_path):
    mod, spec = MODS[key], SPECS[key]
    s, o = dirs(tmp_path)
    f = WheatFetcher(wnames, key, mutate={esmis_url(spec): MUTATIONS[key][1]})
    with pytest.raises(ShapeError):
        mod.run(wnames, fetch=f, now=NOW, state_dir=s, out_dir=o)
    assert list(o.iterdir()) == [] and list(s.iterdir()) == []


@pytest.mark.parametrize("key", MODS)
def test_a_listing_without_a_report_link_is_refused(key, wnames, tmp_path):
    mod, sec = MODS[key], wnames[key]
    s, o = dirs(tmp_path)
    f = WheatFetcher(wnames, key, mutate={sec["listing_url"]: lambda b: b.replace(b"release-files", b"files")})
    with pytest.raises(ShapeError):
        mod.run(wnames, fetch=f, now=NOW, state_dir=s, out_dir=o)
    assert list(o.iterdir()) == [] and list(s.iterdir()) == []


@pytest.mark.parametrize("key", MODS)
def test_a_second_copy_that_disagrees_refuses_the_run(key, wnames, tmp_path):
    from common import ConformanceError
    mod, spec, sec = MODS[key], SPECS[key], wnames[key]
    csv_url = sec["second_csv_url"].format(uuid=spec["uuid"])
    s, o = dirs(tmp_path)
    f = WheatFetcher(wnames, key, mutate={csv_url: lambda b: qs_change(b, **QS_DISAGREE[key])})
    with pytest.raises(ConformanceError):
        mod.run(wnames, fetch=f, now=NOW, state_dir=s, out_dir=o)
    assert list(o.iterdir()) == [] and list(s.iterdir()) == []


@pytest.mark.parametrize("how", ["down", "no_query_id", "csv_changed"])
@pytest.mark.parametrize("key", MODS)
def test_a_second_copy_that_cannot_be_used_does_not_stop_the_relay_and_tests_come_later(key, how, wnames, tmp_path, capsys):
    mod, spec, sec = MODS[key], SPECS[key], wnames[key]
    results = sec["second_url"].split("{")[0]
    csv_url = sec["second_csv_url"].format(uuid=spec["uuid"])
    s, o = dirs(tmp_path)
    if how == "down":
        f1 = WheatFetcher(wnames, key, down={results})
    elif how == "no_query_id":
        f1 = WheatFetcher(wnames, key, mutate={results: lambda b: b.replace(b"var uuid=", b"var id=")})
    else:
        f1 = WheatFetcher(wnames, key, mutate={csv_url: lambda b: b.replace(b'"Value"', b'"Val"', 1)})
    p1 = mod.run(wnames, fetch=f1, now=NOW, state_dir=s, out_dir=o)
    l1 = read(p1)
    assert len([l for l in l1 if "cell" in l and l["cell"]["fn"].startswith(sec["namespace"])]) == spec["nrows"]
    assert not [l for l in l1 if "test" in l]
    assert "second copy" in capsys.readouterr().err
    # the copy is back: no new cells, but the tests of the pairs are new, so a file is written (tests only)
    p2 = mod.run(wnames, fetch=WheatFetcher(wnames, key), now="2026-11-21T13:00:00.000000Z", state_dir=s, out_dir=o)
    l2 = read(p2)
    assert len(l2) == spec["ntests"] and all(list(l) == ["test", "call", "expect"] for l in l2)
    assert mod.run(wnames, fetch=WheatFetcher(wnames, key), now="2026-11-21T14:00:00.000000Z", state_dir=s, out_dir=o) is None


@pytest.mark.parametrize("key", MODS)
def test_state_is_saved_only_after_the_publish_succeeds(key, wnames, tmp_path):
    mod = MODS[key]
    s, o = dirs(tmp_path)
    calls = []

    def bad(path):
        calls.append(path)
        raise RuntimeError("publish-stored failed")

    with pytest.raises(RuntimeError):
        mod.run(wnames, fetch=WheatFetcher(wnames, key), now=NOW, state_dir=s, out_dir=o, publish=bad)
    assert len(calls) == 1 and list(s.iterdir()) == [] and not pathlib.Path(calls[0]).exists()
    ok = []
    path = mod.run(wnames, fetch=WheatFetcher(wnames, key), now=NOW, state_dir=s, out_dir=o, publish=ok.append)
    assert ok == [path] and (s / f"{key}.json").exists()
    assert mod.run(wnames, fetch=WheatFetcher(wnames, key), now=NOW, state_dir=s, out_dir=o, publish=ok.append) is None
    assert len(ok) == 1  # nothing to publish, publish not called


def test_a_report_without_wheat_condition_writes_nothing(wnames, tmp_path):
    s, o = dirs(tmp_path)
    spec = SPECS["nass_condition"]
    f = WheatFetcher(wnames, "nass_condition",
                     mutate={esmis_url(spec): lambda b: b.replace(b"Winter Wheat Condition -", b"Winter Wheat Conditionz -")})
    # no rows, so there is nothing to compare either: no file, no state (the register cells wait for the first cell)
    assert nass_condition.run(wnames, fetch=f, now=NOW, state_dir=s, out_dir=o) is None
    assert list(o.iterdir()) == [] and list(s.iterdir()) == []


def test_a_spring_wheat_report_gives_the_spring_cells(wnames, tmp_path):
    s, o = dirs(tmp_path)
    key, spec = "nass_condition", SPECS["nass_condition"]
    f = WheatFetcher(wnames, key, release="esmis_prog2926.txt")
    path = nass_condition.run(wnames, fetch=f, now=NOW, state_dir=s, out_dir=o)
    lines = read(path)
    fq = f"{wnames[key]['namespace']}/{wnames[key]['function']}"
    cells = [l for l in lines if "cell" in l and l["cell"]["fn"] == fq]
    assert len(cells) == 35 and {c["cell"]["args"]["week_ending"]["value"] for c in cells} == {"2026-07-19"}
    assert {c["cell"]["args"]["wheat_class"]["value"] for c in cells} == {"spring"}
    assert len([l for l in lines if "test" in l]) == 35  # the Quick Stats copy has the week too
    got = {(c["cell"]["args"]["state"]["value"], c["cell"]["args"]["condition"]["value"]): c["value"]["value"] for c in cells}
    assert got[("US", "fair")] == "35" and got[("MN", "very_poor")] == "0" and got[("ND", "good")] == "52"


# ---- history mode: the Quick Stats CSV as the first copy, the newest report as the second ---------------------------

@pytest.mark.parametrize("key", MODS)
def test_history_mode_relays_the_quick_stats_rows_and_tests_them_against_the_report(key, wnames, tmp_path):
    mod, spec, sec = MODS[key], SPECS[key], wnames[key]
    s, o = dirs(tmp_path)
    f = WheatFetcher(wnames, key)
    path = mod.run(wnames, fetch=f, now=NOW, state_dir=s, out_dir=o, mode="history")
    lines = read(path)
    fq = f"{sec['namespace']}/{sec['function']}"
    cells = [l for l in lines if "cell" in l and l["cell"]["fn"] == fq]
    tests = [l for l in lines if "test" in l]
    csv_url = sec["second_csv_url"].format(uuid=spec["uuid"])
    assert len(cells) == spec["history_cells"] and len(tests) == spec["history_tests"]
    assert {c["source"]["url"] for c in cells} == {csv_url}
    assert {c["source"]["sha256"] for c in cells} == {sha256(wfixture(spec["csv"]))}
    # the query asks from the table's first year, not from this year
    assert sec["second_url"].format(from_year=sec["history_from_year"]) in f.urls
    # the values are the Quick Stats ones as numbers (6.3, not 6.30)
    one = next(c for c in cells if c["cell"]["args"]["state"]["value"] == "US")
    assert re.match(r"^-?\d+(\.\d+)?$", one["value"]["value"])
    # a daily run after the history run emits only what is newer than the history
    again = mod.run(wnames, fetch=WheatFetcher(wnames, key), now="2026-11-22T12:00:00.000000Z", state_dir=s, out_dir=o)
    assert again is None


# ---- the register: six cells of the dataset, with the terms page's hash ---------------------------------------------

def test_the_register_entries_parse_and_name_the_terms_pages():
    entries = reg.parse(wfixture("register_wheat.json"))
    by = {e["source_domain"]: e for e in entries}
    assert sorted(by) == ["eia.gov/diesel_retail_price", "nass.usda.gov/wheat_condition", "nass.usda.gov/wheat_price_received"]
    for e in entries:
        assert e["verdict"] == "RELAY" and e["licence_url"].startswith("https://") and HEX64.match(e["sha256"])
        assert e["spdx_or_url"] == "public:" + e["licence_url"] and INSTANT.match(e["retrieved"])
    assert by["nass.usda.gov/wheat_price_received"]["licence_url"] == SPECS["nass_price"]["terms"]
    assert by["eia.gov/diesel_retail_price"]["licence_url"] == SPECS["eia_diesel"]["terms"]
    # one page, one hash: both NASS datasets are under the same terms page
    assert by["nass.usda.gov/wheat_price_received"]["sha256"] == by["nass.usda.gov/wheat_condition"]["sha256"]
    assert by["nass.usda.gov/wheat_condition"]["sha256"] == "1802de3d485e238a0b9e9b4b9585acf68740e5ae5a17c32952e075749939abe9"
    assert by["eia.gov/diesel_retail_price"]["sha256"] == "790f1c005668cfbc26313933898ba8074382c029ada32487da08905a7a6a42ab"


def test_every_register_quote_is_in_the_licence_text_byte_for_byte():
    raw = wfixture("LICENCES.md")
    for domain, quotes in QUOTES.items():
        for q in quotes:
            assert q and q == q.strip() and "\n" not in q and q.encode("utf-8") in raw, (domain, q[:60])
    assert b"1802de3d485e238a0b9e9b4b9585acf68740e5ae5a17c32952e075749939abe9" in raw
    assert b"790f1c005668cfbc26313933898ba8074382c029ada32487da08905a7a6a42ab" in raw


@pytest.mark.parametrize("key", MODS)
def test_first_run_writes_the_register_cells_of_the_dataset(key, wnames, tmp_path):
    """register.py's methods and texts. The class lines and the method descriptors belong to register.py, so a feed
    carries the six cells only (as the SEC feed does)."""
    mod, spec, sec = MODS[key], SPECS[key], wnames[key]
    s, o = dirs(tmp_path)
    path = mod.run(wnames, fetch=WheatFetcher(wnames, key), now=NOW, state_dir=s, out_dir=o)
    lines = read(path)
    cls = reg_class(wnames)
    cells = [l for l in lines if "cell" in l and l["cell"]["fn"].startswith(cls + "/")]
    assert sorted(c["cell"]["fn"].rsplit("/", 1)[1] for c in cells) == sorted(REG_METHODS)
    entry = next(e for e in reg.parse(wfixture("register_wheat.json"))
                 if e["source_domain"] == f"{spec['domain']}/{spec['register_code']}")
    for c in cells:
        assert c["cell"]["args"] == {"source": {"type": "string", "value": spec["domain"]},
                                     "code": {"type": "string", "value": spec["register_code"]}}
        assert c["licence"] == wnames["register"]["licence"]
        check_summary(c["summary"])
        assert "source" not in c, "a register cell is ours: a `source` member would make it relayed"
    by = {c["cell"]["fn"].rsplit("/", 1)[1]: c["value"] for c in cells}
    assert by["name"] == {"type": "string", "value": DATASET_NAMES[(spec["domain"], spec["register_code"])]}
    assert by["status"] == {"type": "string", "value": "relayed"}
    assert by["licence_page"] == {"type": "string", "value": spec["terms"]}
    assert by["licence_hash"] == {"type": "string", "value": entry["sha256"]}
    assert by["retrieved"] == {"type": "instant", "value": entry["retrieved"]}
    blob = by["licence_clauses"]
    assert blob["media_type"] == "text/plain" and blob["blob"].startswith("blobs/")
    data = (o / blob["blob"]).read_bytes()
    assert sha256(data) == blob["blob"][len("blobs/"):]
    assert data.decode("utf-8") == " | ".join(QUOTES[spec["domain"]])
    assert not [l for l in lines if "descriptor" in l or "class" in l or ("catalog" in l and cls in l["catalog"])]
    check_order(lines)


@pytest.mark.parametrize("key", MODS)
def test_the_register_cells_come_once(key, wnames, tmp_path):
    mod = MODS[key]
    s, o = dirs(tmp_path)
    mod.run(wnames, fetch=WheatFetcher(wnames, key), now=NOW, state_dir=s, out_dir=o)
    st = json.loads((s / f"{key}.json").read_text())
    assert st["register"]["done"], "the register's own state, as register.py keeps it, under `register`"
    # the cells come again (the data state is gone) but the licence text, by its hash, is the one already registered
    st2 = {k: v for k, v in st.items() if k in ("register",)}
    (s / f"{key}.json").write_text(json.dumps(st2), encoding="utf-8")
    path = mod.run(wnames, fetch=WheatFetcher(wnames, key), now="2026-11-22T12:00:00.000000Z", state_dir=s, out_dir=o)
    lines = read(path)
    assert [l for l in lines if "cell" in l and not l["cell"]["fn"].startswith(reg_class(wnames) + "/")]
    assert not [l for l in lines if "cell" in l and l["cell"]["fn"].startswith(reg_class(wnames) + "/")]
