"""The two NASS wheat feeds' shared parts (nass_price, nass_condition): the ESMIS listing's newest report, the Quick
Stats web-query copy (a results page holding `var uuid`, then the CSV), the state names, and the run. Standard library
only. Design: WHEAT-FEEDS.md 2.7 and 2.8."""
import datetime as dt
import re

import common
import relay
from common import ISO_DATE, ShapeError, shape

ESMIS = "https://esmis.nal.usda.gov"
UUID = re.compile(r'var uuid="([0-9A-Fa-f]{8}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{12})"')
MONTHS = {m: i for i, m in enumerate(["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV",
                                      "DEC"], start=1)}
GEO_LEVELS = ("NATIONAL", "STATE")
RULE = re.compile(r"^-{20,}\s*$")
ROW = re.compile(r"^(\S.*?)\s*\.+:(.*)$")  # "Colorado ...........:  4.17 ..." (a row label with its dot leader)


def state_codes() -> dict:
    """NASS report name -> code ("North Dakota" -> "ND", "United States" -> "US")."""
    return {name: code for code, name in common.nass_states().items()}


def qs_state(name: str) -> str:
    """A Quick Stats State value ("US TOTAL", "NORTH DAKOTA") -> code."""
    if name == "US TOTAL":
        return "US"
    for code, full in common.nass_states().items():
        if code != "US" and full.upper() == name:
            return code
    raise ShapeError(f"Quick Stats: unknown state {name!r}")


def report_state(name: str, codes: dict) -> str:
    code = codes.get(name)
    if code is None:
        raise ShapeError(f"ESMIS report: unknown state name {name!r}")
    return code


def check_iso(day: str, what: str) -> str:
    shape(isinstance(day, str) and ISO_DATE.match(day), f"{what}: bad date {day!r}")
    try:
        dt.date.fromisoformat(day)
    except ValueError as e:
        raise ShapeError(f"{what}: bad date {day!r}") from e
    return day


def uuid_of(results: bytes) -> str:
    m = UUID.search(common.decode(results))
    shape(m, "Quick Stats results page: no query id (var uuid)")
    return m.group(1)


def newest_report(sec: dict, fetch) -> str:
    """The URL of the newest report on the ESMIS listing (the first link of release_pattern)."""
    html = common.decode(fetch(sec["listing_url"]))
    m = re.search(sec["release_pattern"], html)
    shape(m, f"ESMIS listing {sec['listing_url']}: no report link")
    return ESMIS + m.group(1)


def results_url(sec: dict, from_year: int) -> str:
    return sec["second_url"].format(from_year=from_year)


def _csv(url: str, fetch) -> bytes:
    try:
        return fetch(url)
    except (common.NotPublished, common.RateLimited) as e:
        raise ShapeError(str(e)) from e


def csv_url_of(sec: dict, from_year: int, fetch) -> str:
    """The CSV's URL of the web query from `from_year`: the results page is fetched for its query id."""
    return sec["second_csv_url"].format(uuid=uuid_of(fetch(results_url(sec, from_year))))


def run(key, names, *, fetch, now, state_dir, out_dir, publish, mode, parse, parse_qs, emit, year_offset):
    """Daily: the newest report (first copy) with the Quick Stats copy of the years from now minus `year_offset` as the
    conformance copy. History: the Quick Stats rows from `history_from_year` (first copy), the newest report the copy."""
    sec = names[key]
    blobs = {}

    def emit_one(rows, st, src):
        lines, st = emit(rows, st, names, src)
        if lines:  # the six register cells of the dataset, once, with the first cells
            reg, st = relay.register_lines(names, key, st, blobs)
            lines += reg
        return lines, st

    if mode == "history":
        report = newest_report(sec, fetch)
        csv_url = csv_url_of(sec, sec["history_from_year"], fetch)
        inputs = lambda st: [(csv_url, parse_qs)]  # noqa: E731
        second = (report, parse)
    else:
        from_year = int(now[:4]) - year_offset
        inputs = lambda st: [(newest_report(sec, fetch), parse)]  # noqa: E731

        def second_parse(results: bytes):
            return parse_qs(_csv(sec["second_csv_url"].format(uuid=uuid_of(results)), fetch))
        second = (results_url(sec, from_year), second_parse)
    return relay.run_series(
        key, names, fetch=fetch, now=now, state_dir=state_dir, out_dir=out_dir,
        publish=relay.publisher(out_dir, blobs, publish), inputs=inputs, second=second,
        keycols=sec["keys"], emit_one=emit_one)

