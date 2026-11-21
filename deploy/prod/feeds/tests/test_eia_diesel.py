"""The EIA diesel feed (eia_diesel: US on-highway diesel retail price, weekly), written before the script. Design:
../WHEAT-FEEDS.md. Written to fail until eia_diesel.py, wheat_names.toml and common.wheat_names exist; every expectation
was checked against the real fixtures (../fixtures/wheat/SOURCES.md).

First copy: the EIA history page (HTML table of every week since 1994-03-21, stdlib-parsable). Second copy: the
Gasoline and Diesel Fuel Update workbook of recent prices (XLSX: a zip of XML, so the standard library reads it; the
full-history .xls of the same page is the old BIFF format and cannot be read)."""
import datetime as dt
import json
import pathlib
import re
import zipfile
import io
from decimal import Decimal

import pytest

import common
import eia_diesel
import register as reg
from common import ConformanceError, ShapeError
from conftest import PRODUCTION, REHEARSAL
from helpers import (DNS, NAME, call_text, canon, check_order, check_source_object, check_summary, host_of, sha256,
                     split_lines)
from wheat_specs import (DATASET_NAMES, QUOTES, SPECS, WheatFetcher, rep, rowkey, wfixture, xlsx_replace)

KEY = "eia_diesel"
SPEC = SPECS[KEY]
NOW = "2026-11-21T12:00:00.000000Z"
REG_METHODS = ["name", "status", "licence_page", "licence_hash", "licence_clauses", "retrieved"]
HIST, XLSX = SPEC["first"][0][0], "eia_diesel_recent.xlsx"

MUTATIONS = [
    rep(b"Year-Month", b"Year-Mon"),
    rep(b"End Date", b"Date", -1),
    rep(b"1.106", b"abc"),
    rep(b"03/21&nbsp;", b"3-21&nbsp;"),
    rep(b"03/28&nbsp;", b"04/28&nbsp;"),  # a week that is not in the row's month
    rep(b"03/28&nbsp;", b"03/21&nbsp;"),  # the same week twice
    rep(b"&nbsp;&nbsp;2026-Nov", b"&nbsp;&nbsp;2026-Xyz"),
    rep(b"<tbody>", b"<tbod>"),
    lambda b: b"",
    lambda b: b[: b.index(b"</tbody>")],  # cut off inside the table
]
XLSX_MUTATIONS = [
    lambda b: xlsx_replace(b, "xl/sharedStrings.xml", b"Average_Price_On_Highway_Diesel", b"Average_Price"),
    lambda b: xlsx_replace(b, "xl/worksheets/sheet1.xml", b"<v>5.9370000000000003</v>", b"<v>5.93712345</v>"),  # not to 3 places
    lambda b: xlsx_replace(b, "xl/worksheets/sheet1.xml", b"<v>5.9370000000000003</v>", b"<v>abc</v>"),
    lambda b: xlsx_replace(b, "xl/worksheets/sheet1.xml", b"<v>46342</v>", b"<v>46342.5</v>"),  # a date with a time of day
    lambda b: b"",
    lambda b: b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1" + bytes(600),  # the old BIFF .xls: the standard library cannot read it
]


@pytest.fixture(scope="session")
def wnames():
    return common.wheat_names(REHEARSAL)


def dirs(tmp_path):
    s, o = tmp_path / "state", tmp_path / "out"
    s.mkdir(), o.mkdir()
    return s, o


def read(path):
    return [json.loads(l) for l in pathlib.Path(path).read_text(encoding="utf-8").splitlines()]


def rows():
    return eia_diesel.parse(wfixture(HIST))


def second():
    return eia_diesel.parse_xlsx(wfixture(XLSX))


def src(names):
    return {"url": names[KEY]["url"], "retrieved": NOW, "sha256": sha256(wfixture(HIST))}


def fq_of(names):
    return f"{names[KEY]['namespace']}/{names[KEY]['function']}"


# ---- names, host rule ---------------------------------------------------------------------------------------------

def test_the_table_says_what_the_design_says(wnames):
    sec = wnames[KEY]
    ns = f"{REHEARSAL}/relay/eia.gov"
    assert sec["namespace"] == ns and sec["function"] == "us_diesel_retail_price" and NAME.match(sec["function"])
    parts = ns.split("/")
    assert DNS.match(parts[0]) and parts[1] == "relay" and DNS.match(parts[2])
    assert sec["keys"] == [] and sec["date_arg"] == "date" and sec["unit"] == "USD"
    assert sec["source_name"] == "eia.gov" and sec["register_source"] == "eia.gov"
    assert sec["register_code"] == "diesel_retail_price"
    assert sec["takeover"] == f"https://{REHEARSAL}/takeover/eia.gov"
    assert sec["licence"] == "public:" + SPEC["terms"] and sec["licence_fallback"] == SPEC["terms"]
    assert sec["url"] == "https://www.eia.gov/dnav/pet/hist/LeafHandler.ashx?n=pet&s=emd_epd2d_pte_nus_dpg&f=w"
    assert sec["second_url"] == "https://www.eia.gov/petroleum/gasdiesel/includes/dieselfuel_recent_prices_and_SEs.xlsx"
    assert "{host}" not in json.dumps(sec)


def test_the_cli_refuses_production_before_any_fetch(tmp_path, monkeypatch, capsys):
    def boom(*a, **k):
        raise AssertionError("a fetch before the host was checked")
    monkeypatch.setattr(common, "http_get", boom)
    s, o = dirs(tmp_path)
    with pytest.raises(SystemExit) as e:
        eia_diesel.main(["--host", PRODUCTION, "--state-dir", str(s), "--out-dir", str(o)])
    assert e.value.code == 2
    err = capsys.readouterr().err
    assert PRODUCTION in err and "rehearsal" in err
    assert list(s.iterdir()) == [] and list(o.iterdir()) == []


def test_the_cli_has_no_default_host(tmp_path):
    s, o = dirs(tmp_path)
    for argv in (["--state-dir", str(s), "--out-dir", str(o)],
                 ["--host", "example.com", "--state-dir", str(s), "--out-dir", str(o)]):
        with pytest.raises(SystemExit) as e:
            eia_diesel.main(argv)
        assert e.value.code == 2


# ---- the history page (first copy) ---------------------------------------------------------------------------------

def test_parse_exact_decimals_absent_weeks_absent():
    rs = rows()
    assert len(rs) == SPEC["nrows"]
    by = {rowkey(SPEC, r): r for r in rs}
    assert len(by) == len(rs)
    for k, v in SPEC["present"].items():
        assert by[k]["value"] == v, (k, by[k]["value"], v)  # as printed: 5.810 keeps its zero, nothing rescaled
    for k in SPEC["absent"]:
        assert k not in by
    for r in rs:
        assert set(r) == {"date", "value"} and re.match(r"^\d{4}-\d\d-\d\d$", r["date"])
        assert re.match(r"^\d+\.\d{3}$", r["value"])
        assert dt.date.fromisoformat(r["date"]).weekday() == 0, "EIA's end dates are Mondays"


def test_parse_reads_the_page_as_it_is():
    # the first row of the series starts in its third week column; the page has spacer rows between years and `&nbsp;`
    # for the weeks a month does not have: none of those is a row
    rs = rows()
    assert rs[0] == {"date": "1994-03-21", "value": "1.106"} and rs[1] == {"date": "1994-03-28", "value": "1.107"}
    assert rs[-1] == {"date": "2026-11-16", "value": "5.937"}
    assert [r["date"] for r in rs if r["date"].startswith("2022-06")] == ["2022-06-06", "2022-06-13", "2022-06-20", "2022-06-27"]
    assert len({r["date"][:7] for r in rs if r["date"].startswith("2026")}) == 11  # January to November 2026


@pytest.mark.parametrize("i", range(len(MUTATIONS)))
def test_page_parser_refuses_a_changed_shape(i):
    data = wfixture(HIST)
    bad = MUTATIONS[i](data)
    assert bad != data
    with pytest.raises(ShapeError) as e:
        eia_diesel.parse(bad)
    assert str(e.value), "a clear message"


# ---- the workbook (second copy) ------------------------------------------------------------------------------------

def test_workbook_gives_the_united_states_weeks_as_clean_decimals():
    data = wfixture(XLSX)
    rs = second()
    assert len(rs) == 14 and rs[0] == {"date": "2026-08-17", "value": "5.454"} and rs[-1] == {"date": "2026-11-16", "value": "5.937"}
    # the workbook stores 5.937 as the double 5.9370000000000003: the value is the shortest decimal that is that double
    sheet = zipfile.ZipFile(io.BytesIO(data)).read("xl/worksheets/sheet1.xml")
    assert b"<v>5.9370000000000003</v>" in sheet
    assert all(re.match(r"^\d+\.\d{1,3}$", r["value"]) for r in rs)
    assert len({r["date"] for r in rs}) == 14 and all(dt.date.fromisoformat(r["date"]).weekday() == 0 for r in rs)
    # the workbook also has the regions (PADDs, California): they are not this function's cells
    shared = zipfile.ZipFile(io.BytesIO(data)).read("xl/sharedStrings.xml")
    assert b"Gulf Coast (PADD 3)" in shared and b"United States" in shared


@pytest.mark.parametrize("i", range(len(XLSX_MUTATIONS)))
def test_workbook_parser_refuses_a_changed_shape(i):
    data = wfixture(XLSX)
    bad = XLSX_MUTATIONS[i](data)
    assert bad != data
    with pytest.raises(ShapeError) as e:
        eia_diesel.parse_xlsx(bad)
    assert str(e.value)


def test_the_two_copies_agree_on_the_fixtures():
    a = {r["date"]: r["value"] for r in rows()}
    b = {r["date"]: r["value"] for r in second()}
    assert set(b) <= set(a)
    assert all(Decimal(a[d]) == Decimal(b[d]) for d in b)


# ---- emit ----------------------------------------------------------------------------------------------------------

def test_first_run_lines(wnames):
    sec = wnames[KEY]
    rs = rows()
    s = src(wnames)
    lines, state = eia_diesel.emit(rs, {}, wnames, s)
    check_order(lines)
    fns, cats, cells, tests = split_lines(lines)
    fq = fq_of(wnames)
    assert len(fns) == 1 and fns[0]["function"] == fq and not tests
    sig = fns[0]["signature"]
    assert sig["order"] == ["date"] and sig["args"] == {"date": {"type": "date", "valid": True}}
    assert sig["returns"] == {"type": "number", "unit": "USD"} and "bound" not in fns[0]
    assert len(cells) == len(rs)
    for r, c in zip(rs, cells):
        assert set(c) == {"cell", "value", "licence", "summary", "source"}
        assert c["cell"] == {"fn": fq, "args": {"date": {"type": "date", "value": r["date"]}}}
        assert c["value"] == {"type": "number", "value": canon(r["value"])}  # 5.810 -> 5.81
        assert c["licence"] == "public:" + SPEC["terms"]
        check_summary(c["summary"])
        for must in (sec["source_name"], "relayed by", "datumesh.com", sec["takeover"], canon(r["value"]), r["date"],
                     *SPEC["summary_words"]):
            assert must in c["summary"], must
        check_source_object(c["source"], host_of(sec["namespace"]), name="eia.gov", url=s["url"], sha=s["sha256"],
                            takeover=sec["takeover"], retrieved=NOW)
    assert json.loads(json.dumps(state)) == state and state != {}


def test_catalogue_line(wnames):
    sec = wnames[KEY]
    rs = rows()
    lines, _ = eia_diesel.emit(rs, {}, wnames, src(wnames))
    _, cats, _, _ = split_lines(lines)
    fq = fq_of(wnames)
    c = cats[0]
    assert len(cats) == 1 and set(c) == {"catalog", "kind", "label", "description", "args", "examples", "dictionary"}
    assert c["catalog"] == fq and c["kind"] == "function" and c["dictionary"] == {}
    assert c["label"] and len(c["label"].encode()) <= 120 and 0 < len(c["description"].encode()) <= 1024
    for must in ("eia.gov", "datumesh.com", *SPEC["description_words"]):
        assert must in c["description"], must
    assert set(c["args"]) == {"date"} and c["args"]["date"]
    assert [e["call"] for e in c["examples"]] == [f"{fq}(date: 2026-11-16)", f"{fq}(date: 2026-11-09)"]
    assert [e["expected"] for e in c["examples"]] == [{"type": "number", "value": "5.937"}, {"type": "number", "value": "6.127"}]


def test_second_run_emits_nothing_new(wnames):
    rs, s = rows(), src(wnames)
    first, state = eia_diesel.emit(rs, {}, wnames, s)
    state = json.loads(json.dumps(state))
    again, state2 = eia_diesel.emit(rs, state, wnames, s)
    assert again == [] and state2 == state


def test_only_weeks_after_the_state_are_emitted(wnames):
    rs, s = rows(), src(wnames)
    cut = "2026-10-26"
    old, state = eia_diesel.emit([r for r in rs if r["date"] <= cut], {}, wnames, s)
    new, state2 = eia_diesel.emit(rs, json.loads(json.dumps(state)), wnames, s)
    fns, cats, cells, tests = split_lines(new)
    assert not fns and not cats and not tests
    assert [c["cell"]["args"]["date"]["value"] for c in cells] == ["2026-11-02", "2026-11-09", "2026-11-16"]
    assert len(split_lines(old)[2]) + len(cells) == len(rs)
    assert eia_diesel.emit(rs, state2, wnames, s)[0] == []


# ---- conformance ---------------------------------------------------------------------------------------------------

def test_conformance_is_a_test_per_week_both_copies_have_and_a_disagreement_is_refused(wnames):
    rs, sc = rows(), second()
    tests = eia_diesel.conformance(rs, sc, wnames)
    fq = fq_of(wnames)
    assert len(tests) == 14
    assert tests[-1] == {"test": fq, "call": call_text(fq, ["date"], {"date": "2026-11-16"}),
                         "expect": {"type": "number", "value": "5.937"}}
    assert [t["call"] for t in tests] == [call_text(fq, ["date"], {"date": r["date"]}) for r in sc]
    assert len(eia_diesel.conformance(rs, sc[1:], wnames)) == 13  # a week only one copy has is ignored
    bad = [dict(r) for r in sc]
    bad[-1]["value"] = "5.938"
    with pytest.raises(ConformanceError) as e:
        eia_diesel.conformance(rs, bad, wnames)
    assert fq in str(e.value)


# ---- run -----------------------------------------------------------------------------------------------------------

def test_run_writes_one_file_then_nothing(wnames, tmp_path, capsys):
    s, o = dirs(tmp_path)
    f = WheatFetcher(wnames, KEY)
    path = eia_diesel.run(wnames, fetch=f, now=NOW, state_dir=s, out_dir=o)
    assert path is not None and pathlib.Path(path).parent == o
    lines = read(path)
    check_order(lines)
    fq = fq_of(wnames)
    cells = [l for l in lines if "cell" in l and l["cell"]["fn"] == fq]
    tests = [l for l in lines if "test" in l]
    assert len(cells) == 71 and len(tests) == 14 and {t["test"] for t in tests} == {fq}
    assert all(c["source"]["retrieved"] == NOW and c["source"]["url"] == wnames[KEY]["url"] for c in cells)
    assert f.urls == [wnames[KEY]["url"], wnames[KEY]["second_url"]] and all(u.startswith("https://") for u in f.urls)
    st = json.loads((s / f"{KEY}.json").read_text())
    assert st["last_date"] == "2026-11-16" and st["tested"]
    assert re.search(r"eia_diesel: \d+ cells, 14 tests written; second copy: 14 pairs compared", capsys.readouterr().err)
    again = eia_diesel.run(wnames, fetch=f, now=NOW, state_dir=s, out_dir=o)
    assert again is None and len(list(o.iterdir())) == 2  # the file and the register's blobs directory
    assert json.loads((s / f"{KEY}.json").read_text()) == st


def test_a_new_week_is_the_only_new_cell(wnames, tmp_path):
    s, o = dirs(tmp_path)
    cut = lambda b: b.replace(b"<td class='B5'>11/16&nbsp;</td>\n <td class='B3'>5.937&nbsp;&nbsp;&nbsp;</td>",  # noqa: E731
                              b"<td class='B5'>&nbsp;</td>\n <td class='B3'>&nbsp;&nbsp;&nbsp;</td>")
    assert cut(wfixture(HIST)) != wfixture(HIST)
    p1 = eia_diesel.run(wnames, fetch=WheatFetcher(wnames, KEY, mutate={wnames[KEY]["url"]: cut}), now=NOW,
                        state_dir=s, out_dir=o)
    assert json.loads((s / f"{KEY}.json").read_text())["last_date"] == "2026-11-09"
    p2 = eia_diesel.run(wnames, fetch=WheatFetcher(wnames, KEY), now="2026-11-24T12:00:00.000000Z", state_dir=s, out_dir=o)
    l2 = read(p2)
    cells = [l for l in l2 if "cell" in l]
    assert [c["cell"]["args"]["date"]["value"] for c in cells] == ["2026-11-16"]
    assert [l for l in l2 if "test" in l] == [{"test": fq_of(wnames), "call": call_text(fq_of(wnames), ["date"], {"date": "2026-11-16"}),
                                               "expect": {"type": "number", "value": "5.937"}}]
    assert not [l for l in l2 if "function" in l or "catalog" in l]


def test_run_refuses_a_changed_page_and_leaves_nothing(wnames, tmp_path):
    s, o = dirs(tmp_path)
    f = WheatFetcher(wnames, KEY, mutate={wnames[KEY]["url"]: MUTATIONS[2]})
    with pytest.raises(ShapeError):
        eia_diesel.run(wnames, fetch=f, now=NOW, state_dir=s, out_dir=o)
    assert list(o.iterdir()) == [] and list(s.iterdir()) == []


def test_a_second_copy_that_disagrees_refuses_the_run(wnames, tmp_path):
    s, o = dirs(tmp_path)
    bump = lambda b: xlsx_replace(b, "xl/worksheets/sheet1.xml", b"<v>5.9370000000000003</v>", b"<v>5.9379999999999997</v>")  # noqa: E731
    f = WheatFetcher(wnames, KEY, mutate={wnames[KEY]["second_url"]: bump})
    with pytest.raises(ConformanceError):
        eia_diesel.run(wnames, fetch=f, now=NOW, state_dir=s, out_dir=o)
    assert list(o.iterdir()) == [] and list(s.iterdir()) == []


@pytest.mark.parametrize("how", ["down", "old_xls", "changed"])
def test_a_second_copy_that_cannot_be_used_does_not_stop_the_relay_and_tests_come_later(how, wnames, tmp_path, capsys):
    second_url = wnames[KEY]["second_url"]
    s, o = dirs(tmp_path)
    if how == "down":
        f1 = WheatFetcher(wnames, KEY, down={second_url})
    elif how == "old_xls":
        f1 = WheatFetcher(wnames, KEY, mutate={second_url: XLSX_MUTATIONS[-1]})
    else:
        f1 = WheatFetcher(wnames, KEY, mutate={second_url: XLSX_MUTATIONS[0]})
    p1 = eia_diesel.run(wnames, fetch=f1, now=NOW, state_dir=s, out_dir=o)
    l1 = read(p1)
    assert len([l for l in l1 if "cell" in l and l["cell"]["fn"] == fq_of(wnames)]) == 71 and not [l for l in l1 if "test" in l]
    assert "second copy" in capsys.readouterr().err
    p2 = eia_diesel.run(wnames, fetch=WheatFetcher(wnames, KEY), now="2026-11-21T13:00:00.000000Z", state_dir=s, out_dir=o)
    l2 = read(p2)
    assert len(l2) == 14 and all(list(l) == ["test", "call", "expect"] for l in l2)
    assert eia_diesel.run(wnames, fetch=WheatFetcher(wnames, KEY), now="2026-11-21T14:00:00.000000Z", state_dir=s, out_dir=o) is None


def test_state_is_saved_only_after_the_publish_succeeds(wnames, tmp_path):
    s, o = dirs(tmp_path)
    calls = []

    def bad(path):
        calls.append(path)
        raise RuntimeError("publish-stored failed")

    with pytest.raises(RuntimeError):
        eia_diesel.run(wnames, fetch=WheatFetcher(wnames, KEY), now=NOW, state_dir=s, out_dir=o, publish=bad)
    assert len(calls) == 1 and list(s.iterdir()) == [] and not pathlib.Path(calls[0]).exists()
    ok = []
    path = eia_diesel.run(wnames, fetch=WheatFetcher(wnames, KEY), now=NOW, state_dir=s, out_dir=o, publish=ok.append)
    assert ok == [path] and (s / f"{KEY}.json").exists()
    assert eia_diesel.run(wnames, fetch=WheatFetcher(wnames, KEY), now=NOW, state_dir=s, out_dir=o, publish=ok.append) is None
    assert len(ok) == 1


# ---- the register --------------------------------------------------------------------------------------------------

def test_first_run_writes_the_register_cells_of_the_dataset(wnames, tmp_path):
    """The six cells of eia.gov / diesel_retail_price with the terms page's hash (register.py's methods and texts; the
    class lines and descriptors are register.py's)."""
    s, o = dirs(tmp_path)
    path = eia_diesel.run(wnames, fetch=WheatFetcher(wnames, KEY), now=NOW, state_dir=s, out_dir=o)
    lines = read(path)
    cls = f"{wnames['register']['namespace']}/{wnames['register']['class']}"
    cells = [l for l in lines if "cell" in l and l["cell"]["fn"].startswith(cls + "/")]
    assert sorted(c["cell"]["fn"].rsplit("/", 1)[1] for c in cells) == sorted(REG_METHODS)
    entry = next(e for e in reg.parse(wfixture("register_wheat.json")) if e["source_domain"] == "eia.gov/diesel_retail_price")
    for c in cells:
        assert c["cell"]["args"] == {"source": {"type": "string", "value": "eia.gov"},
                                     "code": {"type": "string", "value": "diesel_retail_price"}}
        assert c["licence"] == wnames["register"]["licence"] and "source" not in c
        check_summary(c["summary"])
    by = {c["cell"]["fn"].rsplit("/", 1)[1]: c["value"] for c in cells}
    assert by["name"] == {"type": "string", "value": DATASET_NAMES[("eia.gov", "diesel_retail_price")]}
    assert by["status"] == {"type": "string", "value": "relayed"}
    assert by["licence_page"] == {"type": "string", "value": "https://www.eia.gov/about/copyrights_reuse.php"}
    assert by["licence_hash"] == {"type": "string",
                                  "value": "790f1c005668cfbc26313933898ba8074382c029ada32487da08905a7a6a42ab"}
    assert by["retrieved"] == {"type": "instant", "value": entry["retrieved"]}
    blob = by["licence_clauses"]
    assert blob["media_type"] == "text/plain" and blob["blob"].startswith("blobs/")
    data = (o / blob["blob"]).read_bytes()
    assert sha256(data) == blob["blob"][len("blobs/"):]
    assert data.decode("utf-8") == " | ".join(QUOTES["eia.gov"])
    assert not [l for l in lines if "descriptor" in l or "class" in l or ("catalog" in l and cls in l["catalog"])]
    check_order(lines)


def test_the_register_cells_come_once(wnames, tmp_path):
    s, o = dirs(tmp_path)
    eia_diesel.run(wnames, fetch=WheatFetcher(wnames, KEY), now=NOW, state_dir=s, out_dir=o)
    st = json.loads((s / f"{KEY}.json").read_text())
    assert st["register"]["done"]
    (s / f"{KEY}.json").write_text(json.dumps({"register": st["register"]}), encoding="utf-8")
    path = eia_diesel.run(wnames, fetch=WheatFetcher(wnames, KEY), now="2026-11-22T12:00:00.000000Z", state_dir=s, out_dir=o)
    cls = f"{wnames['register']['namespace']}/{wnames['register']['class']}"
    lines = read(path)
    assert [l for l in lines if "cell" in l and not l["cell"]["fn"].startswith(cls + "/")]
    assert not [l for l in lines if "cell" in l and l["cell"]["fn"].startswith(cls + "/")]
