# Wheat feed fixtures: where each came from

All fetched live on 2026-11-21 (UTC 04:21 to 04:33) with `User-Agent: datumesh-feeds/0.1`, no key, no registration, no cookie
that mattered. Trimming only removes whole lines, rows or tables; no value was edited. The tests in `../../tests/` read
these files and check them byte for byte through the parsers.

| Fixture | Source | Raw file (SHA-256, bytes) | Trimmed to |
|---|---|---|---|
| `esmis_agricultural_prices_listing.html` | https://esmis.nal.usda.gov/publication/agricultural-prices | `ap.html` a6ae5865d4a414f6bc346eaf702aea8d9aa9208218a5786b17e56880a78a4136 | the releases table: header and the three newest rows (Oct 30, Sep 29, Aug 31 2026) |
| `esmis_agpr1026.txt` | https://esmis.nal.usda.gov/sites/default/release-files/796128/agpr1026.txt (Agricultural Prices, released 2026-10-30, September data) | a83fa769095ab0e5b145e97c4dbfeff3e38f0aa9001691b648812958086059a5, 161194 B | title and release lines; the contents lines of the wheat tables (they look like table titles but are not tables); the monthly table "All Wheat, Corn, and Soybeans by Month - United States: 2026"; the All, Winter, Durum and Spring Wheat state tables; the Oats state table as a table that is not wheat |
| `esmis_crop_progress_listing.html` | https://esmis.nal.usda.gov/publication/crop-progress | `cp.html` 0e0a5d41ecbbfa03418c140d66515462deead0f5e6866bb9d255bed0f6838cb2 | header and the three newest rows (Nov 16, 9, 2 2026) |
| `esmis_prog4626.txt` | https://esmis.nal.usda.gov/sites/default/release-files/796149/prog4626.txt (Crop Progress, released 2026-11-16, week ending November 15) | 3cba9fb492d07ad9afaa0abe725a6a7522853633dc1fd62166670e6d6361910d, 43061 B | title lines; Soybeans Harvested, Winter Wheat Planted, Winter Wheat Condition, Days Suitable for Fieldwork |
| `esmis_prog2926.txt` | https://esmis.nal.usda.gov/sites/default/release-files/795983/prog2926.txt (Crop Progress, released 2026-07-20, week ending July 19) | ae8f654ce28391d3b67892a289509b94752ee220128b01f6589e0b7d38e45a4b, 69744 B | title lines; Spring Wheat Headed, Spring Wheat Condition, Barley Headed |
| `qs_results_price.html`, `qs_results_condition.html` | https://quickstats.nass.usda.gov/results?commodity_desc=WHEAT&statisticcat_desc=PRICE%20RECEIVED&freq_desc=MONTHLY&year__GE=2024 and `...statisticcat_desc=CONDITION&year__GE=2026` | 38052 B each | the seven lines of the page script that hold `var uuid="..."` (the query's id: E8457A47-5007-3D8E-BCAD-E19216C7333A for price, E0C56639-0164-3ED7-B37A-83104AEEA075 for condition); the rest is a 100 KB grid page |
| `qs_wheat_price.csv` | https://quickstats.nass.usda.gov/data/spreadsheet/E8457A47-5007-3D8E-BCAD-E19216C7333A.csv | `qs_price_2425.csv` f4d0de2583ed3f4190ee7244b10c7af8633a3f94fb5895e3f021402fc659dc27, 353970 B, 2009 rows | the national all-wheat dollars-per-bushel row of every month 2024-01 to 2026-09, and every row (all classes, parity, state and national) of 2025-09, 2026-08 and 2026-09: 213 rows. The server quotes every field |
| `qs_wheat_condition.csv` | https://quickstats.nass.usda.gov/data/spreadsheet/E0C56639-0164-3ED7-B37A-83104AEEA075.csv | `qs_cond_ge26.csv` 04b90b75af44d129b09b0f80251d48470c7d1e226cdee5482913d487a1b4f369, 956386 B, 5040 rows | every row of the weeks ending 2026-07-12, 2026-07-19, 2026-11-08, 2026-11-15: 585 rows (winter, spring and durum; the feed relays winter and spring). Weeks of the 2027 crop carry `Year` 2027 |
| `eia_diesel_hist.html` | https://www.eia.gov/dnav/pet/hist/LeafHandler.ashx?n=pet&s=emd_epd2d_pte_nus_dpg&f=w (Weekly U.S. No 2 Diesel Retail Prices, release 11/17/2026) | `eia_hist.html` 3b1ecb12829c1647742e84bd768687b40928b1c679d7716a66eb201b37384fd8, 178864 B | page head and table header; the rows 1994-Mar to May, 2022-May and Jun, 2025-Dec, 2026-Jan to Nov, and the page's spacer rows; page foot |
| `eia_diesel_recent.xlsx` | https://www.eia.gov/petroleum/gasdiesel/includes/dieselfuel_recent_prices_and_SEs.xlsx | `diesel_recent.xlsx` 071ea1b0a1b6bdcc4bd30c6729a7378f99967c16e50f566454e8f9c583eaa802, 97792 B, 2552 data rows | re-zipped with only the sheet changed: the header row; all 11 areas (the nation, the five PADD regions and sub-regions, California) for the last 10 weeks (2026-09-14 to 2026-11-16); the United States for the four weeks before (114 data rows). Shared strings, styles and the rest of the package are the original members |
| `LICENCES.md`, `register_wheat.json` | https://www.nass.usda.gov/data-and-statistics/citation-request (the old path /Data_and_Statistics/Citation_Request/index.php answers 301 to it) and https://www.eia.gov/about/copyrights_reuse.php | the SHA-256 in `register_wheat.json` is of the raw page bytes; fetched twice, same hash both times | `LICENCES.md` has the reuse paragraph of each page as plain text; the quotes of the register are taken from it |

Not fetched as fixtures, only looked at while discovering (see `../../WHEAT-FEEDS.md`): the NASS bulk files
(`https://www.nass.usda.gov/sites/default/files/datasets/qs.crops_20261120.txt.gz` 1.06 GB, `qs.economics_...` 558 MB), the Gasoline and Diesel
Fuel Update page's inline chart of the last 52 weeks, `psw18vwall.xls` (old BIFF format, not readable with the standard library).

Quirks the fixtures keep on purpose

- ESMIS prints `6.30`, Quick Stats `6.3`: the same number. `-` in a Crop Progress table is a zero (the report's footnote says so); Quick Stats prints `0`.
- ESMIS withheld cells are `(D)` and `(S)`; Quick Stats prints them as the Value ` (D)` and ` (S)` with a leading space. Neither is a number and neither is a zero.
- The monthly price table has blank cells for months not yet estimated, and the three year columns are 12 characters wide: blank cells in the middle of a row defeat splitting on spaces.
- Contents lines of the Agricultural Prices report repeat the table titles and wrap onto a line of dots and a page number.
- Crop Progress calls the national row "18 States" (winter wheat) and "6 States" (spring wheat); Quick Stats calls it US TOTAL, and the numbers are the same.
- Quick Stats puts the fall weeks of the 2027 winter wheat crop under `Year` 2027, so the week-ending date, not the year, is the key.
- The EIA history page has spacer rows (colspan 13) between years, blank `&nbsp;` week cells, a first row that starts in its third week column, and prints `5.810`.
- The EIA workbook stores the price as a double: `5.9370000000000003`.
