"""Holdings invented for the demo household, in place of those the Python app's seed made up
after its author's own: other companies, funds, banks, dates, units and amounts.

record_store runs it on the seeded database, before anything is recorded from it.
"""
import hashlib
import sqlite3
from datetime import date

# asset: (name, identifier), and a price in rupees where the seed cached one.
NAMES = {
    6: ("Alphabet Inc", "GOOGL", None),
    11: ("TITAN", "INE280A01028", None),
    20: ("SBI Contra Fund - Direct Plan - Growth", None, None),
    21: ("Motilal Oswal Midcap Fund - Direct Plan - Growth", None, None),
    22: ("Tata Digital India Fund - Direct Plan - Growth", None, None),
    23: ("ICICI Prudential Nifty Next 50 Index Fund - Direct Plan - Growth", None, None),
    24: ("Edelweiss Balanced Advantage Fund - Direct Plan - Growth", None, None),
    25: ("Franklin India Prima Fund - Direct - Growth", None, None),
    26: ("HINDUNILVR", "INE030A01027", 2310),
    27: ("BRITANNIA", "INE216A01030", 5870),
    28: ("WIPRO", "INE075A01022", 246),
    29: ("MARUTI", "INE585B01010", 14900),
    30: ("HCLTECH", "INE860A01027", 1560),
    31: ("HAVELLS", "INE176B01034", 1420),
    32: ("CIPLA", "INE059A01026", 1505),
    33: ("ICICIBANK", "INE090A01021", 1385),
    34: ("NESTLEIND", "INE239A01024", 1240),
    35: ("DABUR", "INE016A01026", 505),
    36: ("ULTRACEMCO", "INE481G01011", 11750),
    37: ("TECHM", "INE669C01036", 1490),
    38: ("LT", "INE018A01030", 3980),
    39: ("COFORGE", "INE591G01025", 1735),
    40: ("BHARTIARTL", "INE397D01024", 2080),
    41: ("NPS - ICICI Scheme E Tier I", "SM007001", None),
    42: ("NPS - ICICI Scheme G Tier I", "SM007003", None),
    43: ("NPS - ICICI Scheme C Tier I", "SM007002", None),
    46: ("EPF - Example Industries", "DEMO00098765432109876", None),
    47: ("Canara Bank FD 2026", "CANARA-FD-2026", None),
    48: ("Axis Bank FD 2026", "AXIS-FD-2026", None),
    49: ("Federal Bank FD 2026", "FEDERAL-FD-2026", None),
    50: ("Union Bank FD 2026", "UNION-FD-2026", None),
    51: ("Kotak Bank FD 2026", "KOTAK-FD-2026", None),
    52: ("Canara Bank FD 2027", "CANARA-FD-2027", None),
    53: ("Canara Bank RD — Monthly ₹6k", "CANARA-RD-2026", None),
    54: ("MSFT", "MSFT", 42100),
    55: ("SETFGOLD", "SETFGOLD", 104),
    56: ("SGBAUG29V", "SGBAUG29V", None),
}

# asset: bank, principal in rupees, rate, first day, last day.
DEPOSITS = {
    47: ("Canara Bank", 1_850_000, 6.85, "2025-03-18", "2026-12-18"),
    48: ("Axis Bank", 145_000, 7.1, "2024-10-14", "2026-04-14"),
    49: ("Federal Bank", 120_000, 7.3, "2024-08-20", "2026-02-20"),
    50: ("Union Bank", 275_000, 7.0, "2024-02-26", "2026-02-26"),
    51: ("Kotak Mahindra Bank", 160_000, 7.15, "2025-03-12", "2026-09-12"),
    52: ("Canara Bank", 52_000, 6.6, "2025-07-07", "2027-07-07"),
    53: ("Canara Bank", 6_000, 6.9, "2024-07-05", "2026-07-05"),
}

# asset: its purchases or vestings, in order: day, units, dollars, rupees for a dollar.
IN_DOLLARS = {
    6: [("2021-03-09", 4, 102.6, 73.1), ("2022-07-12", 6, 114.8, 79.4), ("2023-10-18", 4, 137.9, 83.2)],
    54: [("2023-11-15", 9, 369.6, 83.1), ("2024-05-15", 12, 423.1, 83.5), ("2024-11-15", 12, 415.0, 84.4),
         ("2025-05-15", 15, 453.1, 85.5), ("2025-11-17", 15, 507.5, 88.6)],
}

# asset: how the seed's units and rupees are scaled.
SCALED = {41: 0.73, 42: 1.31, 43: 1.62, 44: 0.84, 46: 1.24}

CARDS = {
    15: ("BANK", "Axis"), 16: ("BANK", "Canara Bank"), 17: ("BANK", "Post Office (PPF)"),
    18: ("BANK", "Federal Bank (joint)"), 19: ("INSURANCE", "Sample Life - Term Plan"),
    20: ("INSURANCE", "Car"), 21: ("INSURANCE", "Scooter"), 22: ("INSURANCE", "Motorcycle"),
    23: ("INSURANCE", "Home"), 24: ("INSURANCE", "Health (family)"), 25: ("INSURANCE", "Health (parents)"),
    26: ("ACCOUNT", "Sample Broker"), 27: ("ACCOUNT", "Sample Fund Platform"), 28: ("ACCOUNT", "Example Securities"),
    29: ("MF_FOLIO", "SBI Funds"), 30: ("MF_FOLIO", "Tata Funds"), 31: ("MF_FOLIO", "Edelweiss"),
    32: ("MF_FOLIO", "Franklin"), 33: ("MF_FOLIO", "DSP"), 34: ("MF_FOLIO", "Invesco"),
}


def rows_of(con, asset):
    return con.execute("SELECT id, type, date, units, amount_inr FROM transactions WHERE asset_id = ? ORDER BY date, id",
                       (asset,)).fetchall()


def change(con, row, **new):
    con.execute(f"UPDATE transactions SET {', '.join(f'{k} = ?' for k in new)} WHERE id = ?", (*new.values(), row))


def months_on(first: str, n: int) -> str:
    d = date.fromisoformat(first)
    m = d.month - 1 + n
    return date(d.year + m // 12, m % 12 + 1, d.day).isoformat()


def invent(path) -> None:
    con = sqlite3.connect(path)
    for asset, (name, identifier, price) in NAMES.items():
        had = con.execute("SELECT identifier FROM assets WHERE id = ?", (asset,)).fetchone()[0]
        con.execute("UPDATE assets SET name = ?, identifier = ? WHERE id = ?",
                    (name, identifier if had else None, asset))
        if price:
            con.execute("UPDATE price_cache SET price_inr = ? WHERE asset_id = ?", (price * 100, asset))

    con.execute("UPDATE assets SET notes = replace(notes, 'TechCorp', 'Example Industries')")

    for asset, (bank, principal, rate, first, last) in DEPOSITS.items():
        con.execute("UPDATE fd_details SET bank = ?, principal_amount = ?, interest_rate_pct = ?, start_date = ?, "
                    "maturity_date = ? WHERE asset_id = ?", (bank, principal * 100, rate, first, last, asset))
        for n, (row, *_) in enumerate(rows_of(con, asset)):
            change(con, row, date=months_on(first, n), amount_inr=-principal * 100)

    for asset, buys in IN_DOLLARS.items():
        rows = rows_of(con, asset)
        assert len(rows) == len(buys), asset
        for (row, kind, *_), (day, units, dollars, rate) in zip(rows, buys):
            note = f"{units} units vested @ ${dollars:.2f} (USD/INR {rate})" if kind == "VEST" else None
            change(con, row, date=day, units=float(units), price_per_unit=dollars, forex_rate=rate,
                   amount_inr=-round(units * dollars * rate) * 100, notes=note)

    for asset, by in SCALED.items():
        for row, kind, day, units, amount in rows_of(con, asset):
            if asset == 46 and abs(amount) == 125_000:
                continue  # the pension contribution, which the law sets
            new = {"amount_inr": round(amount * by / 100) * 100}
            if units:
                new["units"] = round(units * by, 4)
            if asset != 46 and int(day[8:]) <= 25:
                new["date"] = f"{day[:8]}{int(day[8:]) + 3:02d}"
            change(con, row, **new)
        con.execute("UPDATE valuations SET value_inr = CAST(round(value_inr * ? / 100) AS INTEGER) * 100 "
                    "WHERE asset_id = ?", (by, asset))

    (row, *_), = rows_of(con, 55)
    change(con, row, date="2025-11-12", units=340.0, price_per_unit=104.6, amount_inr=-3_556_400,
           notes="340 units @ ₹104.60")

    # The seed buys tens of grams at the price of ten, and values them at the price of one.
    for row, kind, day, units, amount in rows_of(con, 8):
        change(con, row, units=units * 10, price_per_unit=-amount / 100 / (units * 10))

    bond, *interest = rows_of(con, 56)
    change(con, bond[0], date="2021-08-17", units=12.0, price_per_unit=4790.0, amount_inr=-5_748_000,
           notes="12 units @ ₹4790 issue price")
    for n, (row, *_) in enumerate(interest, 1):
        change(con, row, date=months_on("2021-08-17", 6 * n), amount_inr=71_850)

    # The hash of a transaction would still be that of the one it replaced.
    for asset in sorted({*NAMES, *SCALED}):
        for row, *_ in rows_of(con, asset):
            change(con, row, txn_id=hashlib.sha256(f"invented {row}".encode()).hexdigest()[:32])

    for card, (category, label) in CARDS.items():
        fields = con.execute("SELECT fields_json FROM important_data WHERE id = ? AND category = ?",
                             (card, category)).fetchone()[0]
        if category == "MF_FOLIO":
            fields = '{"AMC": "%s"}' % label
        for old, new in (("HDFC0000000", "UTIB0000000"), ("SBIN0000000", "CNRB0000000"), ("ICIC0000000", "FDRL0000000"),
                         ("HUF (John Doe HUF)", "Joint"), ("Treasury Branch", "Head Office")):
            fields = fields.replace(old, new)
        con.execute("UPDATE important_data SET label = ?, fields_json = ? WHERE id = ?", (label, fields, card))
    con.commit()
    con.close()
