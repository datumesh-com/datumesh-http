# Wheat demo feeds: discovery and design (2026-11-21)

Three new relay feeds, all keyless, all USDA- or EIA-owned data: NASS wheat price received (monthly), NASS winter and spring
wheat condition (weekly), EIA US on-highway diesel retail price (weekly). This note is the brief for the scripts; the tests
(`tests/test_nass_wheat.py`, `tests/test_eia_diesel.py`, helper `tests/wheat_specs.py`, fixtures `fixtures/wheat/`) are written first
and fail until the scripts exist. Nothing was registered for, no key or e-mail address was used or sent, nothing was published.
Terms research: `/root/datumesh-libs/build2-licences/WHEAT-TERMS-2026-11-21.md`.

## 1. Discovery

| Dataset | Keyless source (first copy: the cells) | Format | Cadence | History | Second copy (conformance) | Terms page and the sentence that allows reuse |
|---|---|---|---|---|---|---|
| NASS wheat price received, US, $/bu | ESMIS Agricultural Prices report: listing https://esmis.nal.usda.gov/publication/agricultural-prices, file `.../release-files/<id>/agprMMYY.txt` (newest: `/sites/default/release-files/796128/agpr1026.txt`) | fixed-width text report (also .pdf, .zip) | monthly, released the last business days of the month at 3 PM ET for the month before (next: Nov 30 2026) | each file: 3 years of the monthly national all-wheat price (33 months), plus all, winter, durum and spring wheat by state for the month, the month before and the year before. Older releases are in the listing (`?page=N`) | Quick Stats web query CSV, two GETs: results page https://quickstats.nass.usda.gov/results?commodity_desc=WHEAT&statisticcat_desc=PRICE%20RECEIVED&freq_desc=MONTHLY&year__GE=2024 holds `var uuid="..."`, then https://quickstats.nass.usda.gov/data/spreadsheet/{uuid}.csv. No key, no cookie. Same series, structured, back to the start of the series (0.35 MB for 2024 on) | https://www.nass.usda.gov/data-and-statistics/citation-request , sha256 `1802de3d485e238a0b9e9b4b9585acf68740e5ae5a17c32952e075749939abe9`, page text: "Public domain information on the National Agricultural Statistics Service (NASS) Web pages may be freely downloaded and reproduced." |
| NASS winter and spring wheat condition, % of acreage in each class | ESMIS Crop Progress report: listing https://esmis.nal.usda.gov/publication/crop-progress, file `.../prog<WW><YY>.txt` (newest: `/sites/default/release-files/796149/prog4626.txt`) | fixed-width text report (also .pdf, .zip; there is no CSV) | weekly, Mondays 4 PM ET, April 1 to Nov 30 weekly (monthly in winter, per the terms research); the winter wheat table is in the November report, the spring wheat table in the July report and not in the August 30 one | one week per file (the "Previous week/year" rows are other weeks). Listing pages go back years | Quick Stats web query CSV as above with `statisticcat_desc=CONDITION&year__GE=2026`; weekly since 1986 (national), states as reported | same NASS terms page and sentence as above |
| EIA US on-highway diesel retail, $/gal | EIA history page https://www.eia.gov/dnav/pet/hist/LeafHandler.ashx?n=pet&s=emd_epd2d_pte_nus_dpg&f=w (series `EMD_EPD2D_PTE_NUS_DPG`, "Weekly U.S. No 2 Diesel Retail Prices", shown as "Diesel (On-Highway) - All Types") | HTML table, one row per year-month with up to 5 weeks of (End Date, Value) | weekly, a price for each Monday, released Tuesday (11/17/2026, next 11/24/2026) | every week since 1994-03-21 (1705 weeks) | `dieselfuel_recent_prices_and_SEs.xlsx` from the Gasoline and Diesel Fuel Update page: https://www.eia.gov/petroleum/gasdiesel/includes/dieselfuel_recent_prices_and_SEs.xlsx (XLSX = zip of XML, standard library reads it): 232 weeks from 2023-09-11, the nation and 10 regions, with standard errors | https://www.eia.gov/about/copyrights_reuse.php , sha256 `790f1c005668cfbc26313933898ba8074382c029ada32487da08905a7a6a42ab`, "You may use and/or distribute any of our data, files, databases, reports, graphs, charts, and other information products that are on our website or that you receive through our email distribution service." (and "U.S. government publications are in the public domain and are not subject to copyright protection.") |

Series identifiers (Quick Stats `Data Item`, which the parsers map): price `WHEAT - PRICE RECEIVED, MEASURED IN $ / BU`,
`WHEAT, WINTER - ...`, `WHEAT, SPRING, (EXCL DURUM) - ...`, `WHEAT, SPRING, DURUM - ...` (national `State` = `US TOTAL`, `Geo Level` NATIONAL, `Period` JAN to DEC);
condition `WHEAT, WINTER - CONDITION, MEASURED IN PCT VERY POOR | POOR | FAIR | GOOD | EXCELLENT` and the same for `WHEAT, SPRING, (EXCL DURUM)`, keyed by `Week Ending`.
The page text above was fetched twice with the same hash; the 301 from the old `/Data_and_Statistics/Citation_Request/index.php` goes to the URL in the table.

What was looked at and not used

- **NASS bulk files moved.** `https://www.nass.usda.gov/datasets/` is gone (404 behind a redirect); the page is now https://www.nass.usda.gov/datasets and the files are
  `https://www.nass.usda.gov/sites/default/files/datasets/qs.<group>_YYYYMMDD.txt.gz`, groups `animals_products`, `crops` (1.06 GB), `demographics`, `economics` (558 MB), `environmental`, rebuilt daily
  (20261120 now; tab-separated, `SHORT_DESC`, `STATE_ALPHA`, `WEEK_ENDING`, `VALUE` columns, unsorted). Keyless, but 0.5 to 1 GB a pull: kept out of the cron job. Which group holds PRICE RECEIVED was not
  determined (the first 30 MB of crops and of economics had none). If the Quick Stats web query ever goes, this is the fallback for history.
- **Quick Stats web query as a second copy, not the first.** The two-step GET is the web tool's own, undocumented as an API; the API itself needs a key. It is used only as the conformance copy because a second copy that is down
  or has changed does not stop the relay (`relay.second_copy`): a warning and no new tests. Its terms are the NASS page above, no API terms apply (the API terms' "not endorsed or certified by NASS" notice and "no modification" rule are
  kept anyway). The query returns at most 50,000 rows: the history query (`history_from_year`) must stay under it.
- **EIA `psw18vwall.xls`** and `hist_xls/EMD_EPD2D_PTE_NUS_DPGw.xls`: the old BIFF format (`D0 CF 11 E0` header). No standard-library reader; the HTML history page carries the same series. The parser refuses a BIFF file with a clear message.
- **EIA Gasoline and Diesel Fuel Update page** (https://www.eia.gov/petroleum/gasdiesel/): its chart holds the last 52 weeks as `Date.UTC(2026, 10, 16), 5.937` (JavaScript months from 0). Same values; the XLSX is a sturdier second copy.
- **EIA summary page** `pet_pri_gnd_dcus_nus_w.htm`: only the last 6 weeks.

## 2. Design

### 2.1 Files the implementer adds (all under `deploy/prod/feeds/`)

- `nass_price.py`, `nass_condition.py`, `eia_diesel.py`: relay scripts in the interface of the README ("Interface of a relay script"): `parse`, `parse_qs` / `parse_xlsx` (second copy), `emit`, `conformance`, `run`, `main`, `KEY`, `TEXT`.
  The module name is its section in `wheat_names.toml`.
- `wheat_names.toml`: the wheat sections below, **rehearsal host only** (the SEC precedent: `sec_names.toml`), plus the state table. `common.wheat_names(host)` = `common.names(host)` plus these sections; it raises
  `common.NotForProduction` for `datumesh.com` (before any file is read) and `common.UnknownHost` for anything else not listed. `common.names(host)` itself must not gain wheat sections for either host, and the production register must not list the three datasets.
- `common.py`: `NotForProduction(ValueError)`, `wheat_names`.
- `relay.py`: one small change so the argument that carries the valid time can have its own name: a section may have `date_arg` (default `"date"`); `function_line`, `catalog_line`, `cell_line`, `call_text` and `conformance` use it. Rows keep the internal key `"date"`. The existing five sources are unchanged (a patched copy of the existing suite passes: 307 tests, without the CHIRPS raster tests that need numpy).
- The CLI `main(argv)`: `--host` required with no default (the base parser); a host `datumesh.com` prints one line on stderr naming the host and "rehearsal" and exits 2 before any fetch (as `sec.py`); `--mode daily|history` for the two NASS scripts.
- `run_feed.sh` / `install_cron.sh`: add the three modules (not done here; the tests do not cover shell). Daily is enough (a run with nothing new writes nothing); keep to off-peak minutes and one request per second.

### 2.2 Names (spelled with `{host}`, as names.toml does)

| Function | Arguments (valid-time argument last) | Returns | Unit |
|---|---|---|---|
| `{host}/relay/nass.usda.gov/wheat_price_received` | `state: string` (`US` or a USPS code), `wheat_class: string` (`all`, `winter`, `spring`, `durum`), `month: date` (valid, the first day of the month priced) | number | `USD` (per bushel, see the gap) |
| `{host}/relay/nass.usda.gov/wheat_condition` | `state: string` (`US` is NASS's national estimate), `wheat_class: string` (`winter`, `spring`), `condition: string` (`very_poor`, `poor`, `fair`, `good`, `excellent`), `week_ending: date` (valid, the Sunday) | number | `percent` |
| `{host}/relay/eia.gov/us_diesel_retail_price` | `date: date` (valid, the Monday of EIA's end date) | number | `USD` (per gallon, see the gap) |
| `{host}/register/dataset` (existing class) | `source`, `code`: `nass.usda.gov`/`wheat_price_received`, `nass.usda.gov`/`wheat_condition`, `eia.gov`/`diesel_retail_price` | six cells each, status `relayed` | |

Notes on the choices

- The key arguments are `valid: false` strings, the date is `valid: true`, as for every relay. `wheat_class` is not `class` (a word the spec uses). `spring` is spring wheat other than durum (NASS `SPRING, (EXCL DURUM)`; Crop Progress's "Spring Wheat"); durum has its own price and no condition cells.
- `US` for the price is `UNITED STATES` in the report and `US TOTAL` in Quick Stats. For condition it is Crop Progress's "18 States" (winter) and "6 States" (spring) row, and Quick Stats' `US TOTAL`: NASS's national estimate from the states it surveys (18 states carry 90 % of winter wheat acreage). The description says so.
- Condition cells are percents of acreage; a class nobody rated is `0` (the report prints `-` and says it represents zero). A cell NASS withholds (`(D)`), has too few reports for (`(S)`), or has not estimated yet is absent, not zero.
- Price rows exist for the states a table lists; withheld or insufficient cells are absent. The national all-wheat price of a month is in two tables of the report: one cell.
- Values are the published decimals in canonical form (`6.30` is `6.3`, `5.810` is `5.81`, the workbook double `5.9370000000000003` is `5.937`); nothing is rounded, rescaled or converted.
- Summaries and descriptions carry the attribution: NASS's "not endorsed or certified by NASS" notice and its name; EIA's name ("Source: U.S. Energy Information Administration, Gasoline and Diesel Fuel Update"); the takeover URL; "relayed by datumesh.com".

Proposed `wheat_names.toml` (rehearsal host only; a state table of the 50 states plus `"US" = "United States"` follows as `[nass_states]`):

```toml
[hosts."mesh-test.datumesh.com"]
status = "rehearsal"

[nass_price]
namespace = "{host}/relay/nass.usda.gov"
function = "wheat_price_received"
date_arg = "month"
keys = ["state", "wheat_class"]
unit = "USD"
source_name = "nass.usda.gov"
register_source = "nass.usda.gov"
register_code = "wheat_price_received"
licence = "public:https://www.nass.usda.gov/data-and-statistics/citation-request"      # spec-0.6.2 form
licence_fallback = "https://www.nass.usda.gov/data-and-statistics/citation-request"   # for meshes before 0.6.2
takeover = "https://{host}/takeover/nass.usda.gov"
listing_url = "https://esmis.nal.usda.gov/publication/agricultural-prices"
release_pattern = 'href="(/sites/default/release-files/\d+/agpr\d{4}\.txt)"'   # the first match is the newest
second_url = "https://quickstats.nass.usda.gov/results?commodity_desc=WHEAT&statisticcat_desc=PRICE%20RECEIVED&freq_desc=MONTHLY&year__GE={from_year}"   # from_year = year of now - 2
second_csv_url = "https://quickstats.nass.usda.gov/data/spreadsheet/{uuid}.csv"
history_from_year = 2010

[nass_condition]
namespace = "{host}/relay/nass.usda.gov"
function = "wheat_condition"
date_arg = "week_ending"
keys = ["state", "wheat_class", "condition"]
unit = "percent"
source_name = "nass.usda.gov"
register_source = "nass.usda.gov"
register_code = "wheat_condition"
licence = "public:https://www.nass.usda.gov/data-and-statistics/citation-request"
licence_fallback = "https://www.nass.usda.gov/data-and-statistics/citation-request"
takeover = "https://{host}/takeover/nass.usda.gov"
listing_url = "https://esmis.nal.usda.gov/publication/crop-progress"
release_pattern = 'href="(/sites/default/release-files/\d+/prog\d{4}\.txt)"'
second_url = "https://quickstats.nass.usda.gov/results?commodity_desc=WHEAT&statisticcat_desc=CONDITION&year__GE={from_year}"   # from_year = year of now
second_csv_url = "https://quickstats.nass.usda.gov/data/spreadsheet/{uuid}.csv"
history_from_year = 2021

[eia_diesel]
namespace = "{host}/relay/eia.gov"
function = "us_diesel_retail_price"
date_arg = "date"
keys = []
unit = "USD"
source_name = "eia.gov"
register_source = "eia.gov"
register_code = "diesel_retail_price"
licence = "public:https://www.eia.gov/about/copyrights_reuse.php"
licence_fallback = "https://www.eia.gov/about/copyrights_reuse.php"
takeover = "https://{host}/takeover/eia.gov"
url = "https://www.eia.gov/dnav/pet/hist/LeafHandler.ashx?n=pet&s=emd_epd2d_pte_nus_dpg&f=w"
second_url = "https://www.eia.gov/petroleum/gasdiesel/includes/dieselfuel_recent_prices_and_SEs.xlsx"
```

### 2.3 Units: gaps

`units.md` is a closed list; there is no per-bushel or per-gallon unit, and a rate (`{"of": "USD", "per": ...}`) can only have a currency or a string argument on its per side. So:

- `wheat_price_received` and `us_diesel_retail_price` declare `USD` and say in the description that the value is US dollars per bushel (per gallon), "units.md has no per-bushel (per-gallon) unit". **Gap, the same kind as the SEC per-share one**: the unit string cannot tell dollars from dollars per bushel; a verifier or a formula that adds the two would not notice. A closed-list revision would need `USD/bu` and `USD/gal`, or a rate whose per side may be a physical or commodity unit.
- `wheat_condition` is `percent`: it fits (percent of acreage, a number 0 to 100).
- Valid time: `month` for the price is the first day of the month the price is for (the report's table is by month, not by day); `week_ending` is the Sunday NASS's table is headed with; `date` for diesel is EIA's end date (a Monday). Three honest names rather than one `date`.
- EIA's wording asks for an acknowledgment "which includes the publication date" (example "Source: U.S. Energy Information Administration (Oct 2008)"): the cell's `source.retrieved` carries when we fetched it, the page's release date (11/17/2026) is not in a cell. Small gap; the description names EIA as the source.

### 2.4 Licence

The cell `licence` is `public:<terms URL>` (spec-0.6.2 section 8.1 form): NASS `public:https://www.nass.usda.gov/data-and-statistics/citation-request`, EIA `public:https://www.eia.gov/about/copyrights_reuse.php`.
Meshes before 0.6.2 take the terms URL alone (`licence_fallback`), as the other relays use a page URL. The tests pin the `public:` form; switching the table to the fallback is a one-line change in `wheat_names.toml` and the three `licence` expectations.
Conditions kept (from the terms research): acknowledge NASS / EIA; relay values unmodified; the "not endorsed or certified by NASS" notice; no EIA logo; relay only NASS's own survey estimates and EIA's own survey (not third-party licensed series).

### 2.5 Takeover domains

`https://{host}/takeover/nass.usda.gov` and `https://{host}/takeover/eia.gov` (same shape as `ecb.europa.eu`, `treasury.gov`, `bankofengland.co.uk`). Source names `nass.usda.gov`, `eia.gov`; the function namespaces carry the same domains.

### 2.6 Register entries (status relayed)

| source | code | name | terms page | hash |
|---|---|---|---|---|
| `nass.usda.gov` | `wheat_price_received` | USDA NASS wheat price received (monthly, US dollars per bushel) | https://www.nass.usda.gov/data-and-statistics/citation-request | 1802de3d485e238a0b9e9b4b9585acf68740e5ae5a17c32952e075749939abe9 |
| `nass.usda.gov` | `wheat_condition` | USDA NASS winter and spring wheat condition (weekly, percent of acreage) | same | same |
| `eia.gov` | `diesel_retail_price` | EIA US on-highway diesel retail price (weekly, US dollars per gallon) | https://www.eia.gov/about/copyrights_reuse.php | 790f1c005668cfbc26313933898ba8074382c029ada32487da08905a7a6a42ab |

As the SEC feed does, each script writes the six register cells of its dataset itself, on the first run that writes data cells (register.py's `emit` with the entry from `fixtures/wheat/register_wheat.json`, whose
`source_domain` is `<source>/<code>`, and the quotes of `fixtures/wheat/LICENCES.md` joined by " | " as a text blob in `blobs/<sha256>` next to the lines file). The class lines and descriptors stay register.py's; the cells have no `source` member. State key `register`
(register.py's own state). The shared `names.toml` register table and `licences.toml` are not touched (they would put rehearsal-only datasets into production's register). The retrieval time is that of the page fetch in the fixture.

### 2.7 How a run goes

Per `run(names, *, fetch, now, state_dir, out_dir, publish=None, mode="daily")`, state `<state_dir>/<module>.json` (`last_date`, `announced`, `tested`, `register`), one `<module>-<stamp>.jsonl` per run:

- NASS daily: fetch the ESMIS listing, take the first `release_pattern` match as the newest report (`ShapeError` if none), fetch it, parse (first copy). The second copy: fetch the results page for `second_url` (`from_year` as noted), take `var uuid="..."`, fetch the CSV (a failure at any step, or a changed shape, is a warning and no new tests; 404, down, bad CSV). Cells for rows after `last_date`; tests from the pairs both copies have (`relay.new_tests`: the latest 20 dates a key, after the key's mark); a disagreement refuses the run (nothing written, no state).
- NASS `mode="history"`: first copy the Quick Stats CSV from `history_from_year` (cells' `source.url` is the CSV URL), second copy the newest report; rows are the Quick Stats ones, numbers as printed there. After a history run a daily run emits only what is newer.
- EIA: fetch the history page, parse; fetch the workbook for tests (a BIFF file or a changed workbook: warning, no tests). First run writes ~1700 weeks (71 in the fixture).
- Line order: function, catalog, data cells, register cells, tests. A run with new tests and no new cells writes a file (tests only); a run with nothing writes nothing and returns `None`; `publish` failing leaves the state untouched and removes the file. One stderr line per run: `<key>: N cells, M tests written; second copy: K pairs compared`.
- A Crop Progress report with no wheat condition table (winter months) has no rows: nothing written. A condition table without its national row (a truncated file), a state table without its `United States` row, an unknown state name, an unknown column, a non-number are `ShapeError`.

### 2.8 Parsing notes that the fixtures test

- ESMIS price report: the monthly table's year columns are 12 characters wide and cells are blank for months not yet estimated, so split by position, not by spaces; state tables have 20-character columns; table titles also appear in the contents (title, a line "with Comparisons....", a page number) and must not be read as tables; `(D)` and `(S)` are absent; every state name is in the table of 50 states or `United States`.
- Crop Progress: tables found by title `Winter|Spring Wheat Condition - Selected States: Week Ending <Month> <D>, <YYYY>`; columns Very poor, Poor, Fair, Good, Excellent; `-` is `0`; the rows `Previous week` and `Previous year` are skipped; `N States` is `US`.
- Quick Stats CSV: all fields quoted; only the data items above are read (parity, white wheat, hard red wheat and durum condition rows are in the file and ignored); `Period` must be a month for price; the week-ending date is the key for condition; `Value` ` (D)` and ` (S)` are absent; an unknown geo level, period, or column is a `ShapeError`.
- EIA page: rows `YYYY-Mon` with five (End Date `MM/DD`, Value) pairs, the year from the row label, the month of the date must be the row's month; spacer rows and `&nbsp;` cells are skipped; `NA`, `W`, `-` are absent; a week twice is refused. XLSX: only `United States` rows; the date is an integer Excel serial; the price is `repr(float(text))` and must have at most 3 decimals.

## 3. Tests

`tests/test_nass_wheat.py` (57 tests, both NASS feeds), `tests/test_eia_diesel.py` (38), helper `tests/wheat_specs.py` (the design's names and counts written once, a fetcher serving the fixtures, the mutations each parser must refuse).
They cover: the names table (host rule, `public:` licence, units), production and unknown hosts refused (library and CLI, before any fetch), parse into exact decimal cells with absent staying absent, shape refusals, first-run lines (function, catalogue with examples and
dictionaries, cells, source object), second run emits nothing, only newer dates, conformance (a test line per pair, disagreement refused), `run` (one file, then nothing; fetch order and URLs; state only after publish; second copy down or changed does not stop the relay and its tests come later;
disagreement refuses and leaves nothing), history mode, register cells with the terms hash, and that register cells come once.

Expected counts on the fixtures: price 169 cells and 156 tests (33 months of national all-wheat, the rest 3 months by state and class; 20 latest dates a key), condition 95 cells and 95 tests (winter, 19 states-or-national times 5 classes) and 35 and 35 for the spring week,
diesel 71 cells and 14 tests.

Run (python 3.13, standard library plus pytest):

```
docker run --rm -v "$PWD/deploy/prod/feeds:/feeds" -w /feeds python:3.13-slim \
  sh -c "pip install -q pytest && python -B -m pytest -q -p no:cacheprovider tests/test_nass_wheat.py tests/test_eia_diesel.py"
```

Today they fail at collection: `ModuleNotFoundError: No module named 'nass_condition'` (and `eia_diesel`; then `nass_price`, `common.wheat_names`, `common.NotForProduction`, `wheat_names.toml`). Against a throwaway reference implementation kept outside the repository all 95 pass and the existing 307 relay, register and
licence tests (not the CHIRPS raster ones) still pass with the `date_arg` change, so the tests are satisfiable and consistent with the fixtures.

## 4. Open points for the user

1. The Quick Stats web query (results page then CSV) is used only as the conformance copy. Is that acceptable, or should the second copy be the bulk file (keyless, documented, 0.5 to 1 GB a pull)?
2. `public:<url>` is pinned in the tests; confirm before 0.6.2 meshes need the fallback.
3. Units: `USD` for per-bushel and per-gallon prices (a spec gap, §2.3).
4. `wheat_names.toml` separate from `names.toml` and rehearsal only (so `datumesh.com` is refused until the go).
5. The condition feed writes nothing in months the report has no wheat table; winter-month (monthly) reports were not examined.
