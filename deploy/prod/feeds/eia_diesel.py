"""EIA US on-highway diesel retail price (weekly, US dollars per gallon), WHEAT-FEEDS.md section 2. First copy: the EIA
history page (an HTML table: one row per year-month, up to five weeks of End Date and Value); second copy: the
Gasoline and Diesel Fuel Update workbook of recent prices (XLSX, read as a zip of XML: standard library only). The
old BIFF .xls of the same series cannot be read and is refused. EIA's own survey; not endorsed by EIA."""
import datetime as dt
import html as htmllib
import io
import re
import zipfile
import zlib

import common
import relay
from common import ShapeError, is_number, shape

KEY = "eia_diesel"
KEYCOLS = []
MONTHS = {m: i for i, m in enumerate(["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov",
                                      "Dec"], start=1)}
TBODY = re.compile(r"<tbody>(.*?)</tbody>", re.S)
ROW = re.compile(r"<tr>(.*?)</tr>", re.S)
CELL = re.compile(r"<td[^>]*>(.*?)</td>", re.S)
YEAR_MONTH = re.compile(r"^(\d{4})-([A-Z][a-z]{2})$")
MISSING = ("NA", "W", "-", "")
XLSX_HEADER = ["Date", "Geographic_Area", "Average_Price_On_Highway_Diesel", "Standard_Error"]
XLSX_AREA = "United States"


def _text(cell: str) -> str:
    return htmllib.unescape(re.sub(r"<[^>]+>", "", cell)).replace("\xa0", " ").strip()


def parse(data: bytes) -> list:
    """The history page: every week of the table in page order, as {"date": the End Date (a Monday), "value": the
    price as printed}. Blank, NA, W and - weeks are absent; a week twice, a date outside its row's month, a value that
    is not a number, or a row or table that does not fit are ShapeErrors."""
    text = common.decode(data)
    head = re.search(r"<th[^>]*>\s*Year-Month\s*</th>", text)
    shape(head and "End Date" in text and "Value" in text, "EIA history: the table header is not the one known")
    body = TBODY.search(text)
    shape(body, "EIA history: no table body")
    out, seen = [], set()
    for raw in ROW.findall(body.group(1)):
        cells = CELL.findall(raw)
        if len(cells) == 1:
            continue  # a spacer row between the years (colspan 13)
        shape(len(cells) == 11, f"EIA history: a row has {len(cells)} cells, not 11")
        label = _text(cells[0])
        m = YEAR_MONTH.match(label)
        shape(m and m.group(2)[:3] in MONTHS, f"EIA history: bad row label {label!r}")
        year, mon = int(m.group(1)), MONTHS[m.group(2)]
        for j in range(5):
            end, value = _text(cells[1 + 2 * j]), _text(cells[2 + 2 * j])
            if end == "":
                shape(value == "" or value in MISSING, f"EIA history: a value {value!r} with no End Date in {label}")
                continue
            dm = re.match(r"^(\d\d)/(\d\d)$", end)
            shape(dm, f"EIA history: bad End Date {end!r} in {label}")
            day = dt.date(year, int(dm.group(1)), int(dm.group(2))) if int(dm.group(1)) == mon else None
            shape(day is not None, f"EIA history: End Date {end} is not in the row's month {label}")
            shape(day.weekday() == 0, f"EIA history: End Date {day} is not a Monday")
            iso = day.isoformat()
            shape(iso not in seen, f"EIA history: the week {iso} is in the table twice")
            seen.add(iso)
            if value in MISSING:
                continue
            shape(re.match(r"^\d+\.\d+$", value) and is_number(value), f"EIA history: value {value!r} for {iso} is not a number")
            out.append({"date": iso, "value": value})
    shape(out, "EIA history: no weeks")
    return out


def _xlsx_parts(data: bytes):
    try:
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            return z.read("xl/sharedStrings.xml"), z.read("xl/worksheets/sheet1.xml")
    except (zipfile.BadZipFile, zlib.error, KeyError) as e:
        raise ShapeError(f"EIA workbook does not open as an XLSX (a zip of XML): {e}") from e


def parse_xlsx(data: bytes) -> list:
    """The workbook of recent prices: the United States rows, date (an Excel serial day) and price (the double, printed
    as its shortest decimal, at most three places). The regions are not read."""
    shared_xml, sheet_xml = _xlsx_parts(data)
    strings = [htmllib.unescape(re.sub(r"<[^>]+>", "", si)) for si in re.findall(r"<si>(.*?)</si>", shared_xml.decode("utf-8"), re.S)]
    cells = {}
    for row in re.findall(r"<row [^>]*>(.*?)</row>", sheet_xml.decode("utf-8"), re.S):
        for ref, attrs, body in re.findall(r'<c r="([A-Z]+\d+)"([^>]*)>(.*?)</c>', row, re.S):
            v = re.search(r"<v>(.*?)</v>", body)
            if v is None:
                continue
            val = v.group(1)
            if 't="s"' in attrs:
                val = strings[int(val)]
            cells[ref] = val
    head = [cells.get(c + "1") for c in "ABCD"]
    shape(head == XLSX_HEADER, f"EIA workbook: the header is {head}, not {XLSX_HEADER}")
    rows, seen = [], set()
    r = 2
    while f"A{r}" in cells:
        if cells.get(f"B{r}") == XLSX_AREA:
            serial_text, price_text = cells[f"A{r}"], cells.get(f"C{r}")
            shape(re.match(r"^\d+$", serial_text or ""), f"EIA workbook: row {r} date {serial_text!r} is not a whole day")
            day = dt.date(1899, 12, 30) + dt.timedelta(days=int(serial_text))
            shape(day.weekday() == 0, f"EIA workbook: {day} is not a Monday")
            shape(price_text is not None, f"EIA workbook: row {r} has no price")
            try:
                price = float(price_text)
            except ValueError as e:
                raise ShapeError(f"EIA workbook: price {price_text!r} is not a number") from e
            text = repr(price)
            shape("e" not in text and "E" not in text, f"EIA workbook: price {price_text!r} is not a plain decimal")
            decimals = text.split(".")[1] if "." in text else ""
            shape(len(decimals.rstrip("0")) <= 3, f"EIA workbook: price {price_text!r} has more than three decimals")
            value = text.rstrip("0").rstrip(".") if "." in text else text
            iso = day.isoformat()
            shape(iso not in seen, f"EIA workbook: the week {iso} is in the workbook twice")
            seen.add(iso)
            rows.append({"date": iso, "value": value})
        r += 1
    shape(rows, "EIA workbook: no United States rows")
    return rows


def _summary(sec, r, value):
    return (f"US on-highway diesel retail price, week ending (EIA end date) {r['date']}: {value} US dollars per gallon "
            f"(EIA weekly survey){relay.tail(sec)}.")


TEXT = {
    "label": "EIA US on-highway diesel retail price (weekly)",
    "description": ("the weekly US on-highway (all types) diesel retail price, Weekly U.S. No 2 Diesel Retail Prices, in "
                    "US dollars per gallon (the unit is USD because units.md has no per-gallon unit), for the week "
                    "whose EIA end date is the given Monday; source: U.S. Energy Information Administration, Gasoline "
                    "and Diesel Fuel Update (EIA's own survey)"),
    "args": {"date": "the Monday that is EIA's end date for the week"},
    "dictionary": lambda rows: {},
    "summary": _summary,
}


def emit(rows, state, names, source, second_rows=None):
    return relay.emit(KEY, rows, state, names, source, keycols=KEYCOLS, per_key=False, text=TEXT,
                      second_rows=second_rows)


def conformance(rows, second_rows, names):
    return relay.conformance(KEY, rows, second_rows, names, KEYCOLS)


def run(names, *, fetch, now, state_dir, out_dir, publish=None, mode="daily"):
    sec = names[KEY]
    blobs = {}

    def emit_one(rows, st, src):
        lines, st = emit(rows, st, names, src)
        if lines:  # the six register cells of the dataset, once, with the first cells
            reg, st = relay.register_lines(names, KEY, st, blobs)
            lines += reg
        return lines, st

    return relay.run_series(
        KEY, names, fetch=fetch, now=now, state_dir=state_dir, out_dir=out_dir,
        publish=relay.publisher(out_dir, blobs, publish), inputs=lambda st: [(sec["url"], parse)],
        second=(sec["second_url"], parse_xlsx), keycols=KEYCOLS, emit_one=emit_one)


def main(argv=None):
    a = common.base_parser(("daily",), host_check=common.wheat_host_arg).parse_args(argv)
    return common.finish(run(common.wheat_names(a.host), fetch=common.http_get, now=common.now_instant(),
                             state_dir=a.state_dir, out_dir=a.out_dir))


if __name__ == "__main__":
    raise SystemExit(main())
