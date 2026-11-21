"""What the three wheat feeds must be (see ../WHEAT-FEEDS.md). Shared by test_nass_wheat.py and test_eia_diesel.py.

The names the tests expect are written here once (the design), and the tests then check that wheat_names.toml says the
same: the feeds' own table is `common.wheat_names(host)`, separate from names.toml, rehearsal host only (the SEC
precedent: sec_names.toml). Fixtures are in ../fixtures/wheat/ (SOURCES.md there says where each came from)."""
import io
import re
import urllib.error
import zipfile

from conftest import FIXTURES, REHEARSAL

WHEAT = FIXTURES / "wheat"


def wfixture(name: str) -> bytes:
    return (WHEAT / name).read_bytes()


NASS_TERMS = "https://www.nass.usda.gov/data-and-statistics/citation-request"
EIA_TERMS = "https://www.eia.gov/about/copyrights_reuse.php"
QS_CSV = "https://quickstats.nass.usda.gov/data/spreadsheet/{uuid}.csv"
ESMIS = "https://esmis.nal.usda.gov"

# the licence quotes of the register (verbatim from fixtures/wheat/LICENCES.md; the register joins them with " | ")
QUOTES = {
    "nass.usda.gov": [
        "Most of the information available from this site is within the public domain.",
        "Public domain information on the National Agricultural Statistics Service (NASS) Web pages may be freely downloaded and reproduced.",
        "However, it is requested that in any subsequent use of this work, USDA-NASS be given appropriate acknowledgment.",
    ],
    "eia.gov": [
        "U.S. government publications are in the public domain and are not subject to copyright protection.",
        "You may use and/or distribute any of our data, files, databases, reports, graphs, charts, and other information products that are on our website or that you receive through our email distribution service.",
        "However, if you use or reproduce any of our information products, you should use an acknowledgment, which includes the publication date, such as:",
        "Transmission or reproduction of protected items beyond that allowed by fair use as defined in the copyright laws requires the written permission of the copyright owners.",
    ],
}

DATASET_NAMES = {
    ("nass.usda.gov", "wheat_price_received"): "USDA NASS wheat price received (monthly, US dollars per bushel)",
    ("nass.usda.gov", "wheat_condition"): "USDA NASS winter and spring wheat condition (weekly, percent of acreage)",
    ("eia.gov", "diesel_retail_price"): "EIA US on-highway diesel retail price (weekly, US dollars per gallon)",
}

# key: the section of wheat_names.toml and the module name (the same word, as in names.toml)
SPECS = {
    "nass_price": dict(
        domain="nass.usda.gov", function="wheat_price_received", date_arg="month", keycols=["state", "wheat_class"],
        unit="USD", terms=NASS_TERMS, register_code="wheat_price_received",
        first=[("esmis_agpr1026.txt", "release")], nrows=169, ntests=156,
        present={("US", "all", "2026-09-01"): "6.30", ("US", "all", "2026-08-01"): "6.23", ("US", "all", "2024-01-01"): "6.77",
                 ("US", "all", "2025-12-01"): "5.03", ("KS", "all", "2026-09-01"): "6.89", ("CO", "winter", "2025-09-01"): "4.17",
                 ("ND", "durum", "2026-09-01"): "5.57", ("US", "spring", "2026-08-01"): "6.24",
                 ("ID", "spring", "2025-09-01"): "5.67", ("MT", "durum", "2026-08-01"): "5.46"},
        # withheld (D), insufficient reports (S), a month not yet estimated (blank), a class a state does not grow
        absent=[("AZ", "all", "2026-09-01"), ("AR", "all", "2026-09-01"), ("US", "all", "2026-10-01"),
                ("KS", "durum", "2026-09-01")],
        dictionary={"state": {"US": "United States", "KS": "Kansas", "ND": "North Dakota"},
                    "wheat_class": {"all": "all wheat", "winter": "winter wheat", "durum": "durum wheat"}},
        dictionary_complete={"wheat_class": ["all", "winter", "spring", "durum"]},
        release_href="/sites/default/release-files/796128/agpr1026.txt",
        listing="esmis_agricultural_prices_listing.html", listing_key="listing_url",
        results="qs_results_price.html", csv="qs_wheat_price.csv", uuid="E8457A47-5007-3D8E-BCAD-E19216C7333A",
        qs_nrows=169, history_cells=169, history_tests=156,
        summary_words=["US dollars per bushel"],
        description_words=["not endorsed or certified by NASS", "National Agricultural Statistics Service", "USD", "per bushel",
                           "units.md"],
    ),
    "nass_condition": dict(
        domain="nass.usda.gov", function="wheat_condition", date_arg="week_ending",
        keycols=["state", "wheat_class", "condition"], unit="percent", terms=NASS_TERMS, register_code="wheat_condition",
        first=[("esmis_prog4626.txt", "release")], nrows=95, ntests=95,
        present={("US", "winter", "very_poor", "2026-11-15"): "3", ("US", "winter", "excellent", "2026-11-15"): "10",
                 ("KS", "winter", "excellent", "2026-11-15"): "12",
                 ("CA", "winter", "very_poor", "2026-11-15"): "0",  # the report prints "-", which it says represents zero
                 ("MT", "winter", "excellent", "2026-11-15"): "0"},
        absent=[("US", "spring", "good", "2026-11-15"), ("US", "winter", "good", "2026-11-08"),
                ("NE", "winter", "good", "2026-11-14")],
        dictionary={"state": {"US": "United States", "KS": "Kansas"}, "wheat_class": {"winter": "winter wheat"},
                    "condition": {"very_poor": "very poor", "excellent": "excellent"}},
        dictionary_complete={"condition": ["very_poor", "poor", "fair", "good", "excellent"]},
        release_href="/sites/default/release-files/796149/prog4626.txt",
        listing="esmis_crop_progress_listing.html", listing_key="listing_url",
        results="qs_results_condition.html", csv="qs_wheat_condition.csv", uuid="E0C56639-0164-3ED7-B37A-83104AEEA075",
        qs_nrows=565, history_cells=565, history_tests=95,
        summary_words=["percent"],
        description_words=["not endorsed or certified by NASS", "National Agricultural Statistics Service", "percent"],
    ),
    "eia_diesel": dict(
        domain="eia.gov", function="us_diesel_retail_price", date_arg="date", keycols=[], unit="USD", terms=EIA_TERMS,
        register_code="diesel_retail_price",
        first=[("eia_diesel_hist.html", "url")], nrows=71, ntests=14,
        present={("1994-03-21",): "1.106", ("1994-05-30",): "1.098", ("2022-06-20",): "5.810", ("2026-11-02",): "6.292",
                 ("2026-11-16",): "5.937"},
        absent=[("1994-03-07",), ("1994-03-14",), ("2026-11-23",)],  # before the series began; not yet published
        dictionary={}, dictionary_complete=None,
        summary_words=["US dollars per gallon"],
        description_words=["U.S. Energy Information Administration", "USD", "per gallon", "units.md"],
    ),
}


def esmis_url(spec):
    return ESMIS + spec["release_href"]


def routes(names, key, *, release=None):
    """url prefix -> fixture file for each URL a run of `key` fetches. `release` swaps the report fixture."""
    sec, spec = names[key], SPECS[key]
    out = {}
    if key == "eia_diesel":
        out[sec["url"]] = "eia_diesel_hist.html"
        out[sec["second_url"]] = "eia_diesel_recent.xlsx"
        return out
    out[sec["listing_url"]] = spec["listing"]
    out[esmis_url(spec)] = release or spec["first"][0][0]
    out[sec["second_url"].split("{")[0]] = spec["results"]
    out[sec["second_csv_url"].format(uuid=spec["uuid"])] = spec["csv"]
    return out


class WheatFetcher:
    """What the real servers send (fixtures). `mutate` maps a url prefix to a function on the bytes; `down` is a set of
    url prefixes that fail like a dead network (URLError)."""

    def __init__(self, names, key, *, mutate=None, down=(), release=None):
        self.table = routes(names, key, release=release)
        self.mutate, self.down, self.urls = mutate or {}, set(down), []

    def __call__(self, url):
        self.urls.append(url)
        for prefix, name in self.table.items():
            if url == prefix or (url.startswith(prefix) and prefix.endswith("=")):
                break
        else:
            raise AssertionError(f"unexpected url {url}")
        if prefix in self.down:
            raise urllib.error.URLError("down")
        data = wfixture(name)
        return self.mutate[prefix](data) if prefix in self.mutate else data


def xlsx_replace(data: bytes, member: str, old: bytes, new: bytes) -> bytes:
    """The workbook with `old` replaced by `new` (once) in one member: the other members are copied as they are."""
    src = zipfile.ZipFile(io.BytesIO(data))
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
        for info in src.infolist():
            body = src.read(info.filename)
            if info.filename == member:
                assert old in body, old
                body = body.replace(old, new, 1)
            z.writestr(info.filename, body)
    return buf.getvalue()


def rep(old: bytes, new: bytes, count: int = 1):
    def f(b: bytes) -> bytes:
        assert old in b, old
        return b.replace(old, new, count)
    return f


def rowkey(spec, r):
    return tuple(r[c] for c in spec["keycols"]) + (r["date"],)


def instants_ok(s: str) -> bool:
    return re.match(r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{6}Z$", s) is not None


def qs_change(data: bytes, *, match: dict, value: str) -> bytes:
    """The Quick Stats CSV with the Value of the one row that matches changed (same quoting as the server's)."""
    import csv
    rows = list(csv.reader(io.StringIO(data.decode("utf-8"), newline="")))
    head, hit = rows[0], 0
    for r in rows[1:]:
        if all(r[head.index(k)] == v for k, v in match.items()):
            r[head.index("Value")] = value
            hit += 1
    assert hit == 1, hit
    out = io.StringIO()
    csv.writer(out, quoting=csv.QUOTE_ALL, lineterminator="\n").writerows(rows)
    return out.getvalue().encode("utf-8")


# one second-copy value changed so that it disagrees with the report (the value, the match, what it was)
QS_DISAGREE = {
    "nass_price": dict(match={"Year": "2026", "Period": "SEP", "State": "US TOTAL",
                              "Data Item": "WHEAT - PRICE RECEIVED, MEASURED IN $ / BU"}, value="6.4"),
    "nass_condition": dict(match={"Week Ending": "2026-11-15", "State": "US TOTAL",
                                  "Data Item": "WHEAT, WINTER - CONDITION, MEASURED IN PCT GOOD"}, value="44"),
}

# what the report parser must refuse (each changes the shape the job knows; the bytes are the fixture's)
MUTATIONS = {
    "nass_price": [
        rep(b"Agricultural Prices", b"Agricultural Pricez"),
        rep(b"All wheat", b"All whet"),
        rep(b"   6.77 ", b"   abc  "),
        rep(b"Colorado ...........:", b"Narnia .............:"),
        rep(b"7.31", b"7.x1"),
        rep(b":  September 2025   :", b":  Septembre 2025   :"),
        lambda b: b"",
        lambda b: b[: b.index(b"Texas ....")],  # cut inside the first state table
        lambda b: b[: len(b) // 2],
    ],
    "nass_condition": [
        rep(b"Crop Progress", b"Crop Progres"),
        rep(b"Very poor", b"Very pour"),
        rep(b"November 15, 2026", b"November 31, 2026"),
        rep(b"30          46", b"3o          46"),
        rep(b"Arkansas .......:     9          11          30          46           4",
            b"Arkansas .......:     9          11          30          46"),
        rep(b"Texas ..........:     2          17", b"Atlantis .......:     2          17"),
        lambda b: b"",
        lambda b: b[: b.index(b"Montana ........:     -           1")],  # cut inside the condition table
    ],
}

QS_MUTATIONS = {
    "nass_price": [rep(b'"Value"', b'"Val"'), rep(b'"NATIONAL"', b'"COUNTY"'), rep(b'"APR"', b'"XYZ"'),
                   rep(b'"5.7",""', b'"abc",""'), lambda b: b""],
    "nass_condition": [rep(b'"Data Item"', b'"Item"'), rep(b'"NATIONAL"', b'"COUNTY"'),
                       rep(b'"2026-11-08"', b'"11/08/2026"'), rep(b'"8",""', b'"abc",""'), lambda b: b""],
}

# present in the Quick Stats copy, as it prints them (a trailing zero is dropped: 6.30 is 6.3), and absent
QS_PRESENT = {
    "nass_price": {("US", "all", "2026-09-01"): "6.3", ("US", "all", "2024-01-01"): "6.77", ("KS", "all", "2026-09-01"): "6.89",
                   ("ND", "durum", "2026-09-01"): "5.57"},
    "nass_condition": {("US", "winter", "excellent", "2026-11-15"): "10", ("CA", "winter", "very_poor", "2026-11-15"): "0",
                       ("US", "spring", "fair", "2026-07-19"): "35", ("ND", "spring", "good", "2026-07-19"): "52",
                       ("US", "winter", "good", "2026-11-08"): "41"},
}
QS_ABSENT = {
    "nass_price": [("AZ", "all", "2026-09-01"), ("AR", "all", "2026-09-01"), ("US", "all", "2026-10-01")],
    "nass_condition": [("US", "spring", "good", "2026-11-15")],
}
