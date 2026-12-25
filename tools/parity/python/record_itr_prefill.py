"""Records the Python app's reading of the pre-filled file and its comparison of figures.

Run by record.sh from the backend directory of the clone:
  uv run python -m record_itr_prefill <output json>

Inputs come from a fixed seed, so two runs write the same file. Every file is made up from
one template in the department's shape, then changed at random: odd types, missing parts,
other encodings. Only made-up details.
"""
import copy
import json
import random
import sys
from pathlib import Path

from app.engine.itr import comparison, prefill
from app.schemas.itr_models import ReturnInput

rng = random.Random(20261228)
PAN, HUF = "ZZZPZ9999Z", "ZZZHZ9999Z"
TANS = ["ZZZZ99999Z", "YYYY99999Y", "XXXX99999X"]


def party(tan, name):
    return {"tan": tan, "employerOrDeductorOrCollecterName": name}


TEMPLATE = {
    "personalInfo": {
        "pan": PAN, "dob": "1985-04-12", "aadhaarCardNo": "AbCdEfG1hIj2kLm3", "fatherName": "TEST FATHER",
        "assesseeName": {"firstName": "TEST", "middleName": None, "surNameOrOrgName": "TAXPAYER"},
        "assesseeVerName": "TEST KARTA", "assesseVerPan": PAN,
        "address": {"residenceNo": "1 Test House", "residenceName": "Test Building", "roadOrStreet": "Test Road",
                    "localityOrArea": "Test Area", "cityOrTownOrDistrict": "Test City", "stateCode": "15",
                    "pinCode": 999999, "countryCode": "91", "mobileNo": 9999999999, "emailAddress": "taxpayer@example.com"},
        "orgFirmInfo": {"DateOFFormOrIncorp": "1990-01-01"},
    },
    "form26as": {
        "taxPayments": {"taxPayment": [{"bsrCode": "0000001", "dateDep": "2026-06-20", "srlNoOfChaln": 1234, "amt": 26000}]},
        "tdsOnOthThanSals": {"tdSonOthThanSal": [
            {"sectionCode": "94A", "grossAmount": 60000, "taxDeductCreditDtls": {"taxDeductedOwnHands": 6000},
             "employerOrDeductorOrCollectDetl": party(TANS[1], "TEST BANK LIMITED")},
            {"sectionCode": "2AA", "grossAmount": 20000, "taxDeductCreditDtls": {"taxDeductedOwnHands": 2000},
             "employerOrDeductorOrCollectDetl": party(TANS[2], "TEST PROVIDENT FUND")}]},
        "tdsOnSalaries": {"tdsOnSalary": [
            {"totalTDSSal": 400000, "incChrgSal": 2425000, "employerOrDeductorOrCollectDetl": party(TANS[0], "TEST EMPLOYER LIMITED")}]},
        "incomeDeductionsOthersInc": [
            {"othSrcNatureDesc": "DIV", "othSrcOthAmount": 9000}, {"othSrcNatureDesc": "SAV", "othSrcOthAmount": 15000},
            {"othSrcNatureDesc": "IFD", "othSrcOthAmount": 60000}],
    },
    "insights": {"UsrDeductUndChapVIAType": {"Section80TTB": 50000}},
    "form24q": {
        "salaries": {"salary": [{
            "nameOfEmployer": "TEST EMPLOYER LIMITED", "tanOfEmployer": TANS[0],
            "addressDetail": {"addDetail": "5 Example Park", "cityOrTownOrDistrict": "Test City", "stateCode": "15",
                              "pinCode": "999998"},
            "salarys": {"salary": 2000000, "valueOfPerquisites": 480000, "profitsinLieuOfSalary": 20000}}]},
        "incomeDeductions": {"professionalTaxUs16Iii": 2500},
        "usrDeductUndChapVIAType": {"section80C": 150000, "section80CCDEmployer": 100000, "section80TTA": 10000, "section80E": 0},
    },
    "scheduleCFL": {"CarryFwdLossDetail": [
        {"AssessmentYear": "2023-24", "DateOfFiling": "2023-06-26", "StcgLossCF": 300000, "LtcgLossCF": 100000,
         "HpLossCF": 0, "OthSrcLossRaceHorseCF": 0}]},
    "bankAccountDtls": [{"addtnlBankDetails": [
        {"bankName": "TEST BANK", "bankAccountNo": "00000000001", "ifsccode": "zzzz0000001", "AccountType": "SB",
         "useForRefund": "true"}]}],
    "filingStatus": {"returnFileSec": 11, "receiptNo": None, "origRetFiledDate": None},
    "incDeductionsOthIncCPC": [{"itrAy": "2026"}],
}

ODD = [None, "", 0, 0.0, 1, -5, True, False, [], {}, [1], {"a": 1}, "x", "1,000", " 12 ", "1e3", "nan", "inf",
       "١٢٣", "12_000", 12.5, "2026", 2026, "2025-26", "17", 17, 17.0, "000000000000001", "123456789012345",
       "2026-03-15", "15/03/2026", "2026-03-15T10:00:00", "SB", "CA", "NRO", "XX", "true", "True", "TRUE",
       "999999", "099999", "99999", "١٢٣٤٥٦", "  999999 ", "ZZZHZ9999Z", "94A", "2AA", "4DA", "192A", " 94k ",
       "SAV", "IFD", "TAX", "OTH", "DIV", "Test\u00a0Name", "\u2028", "\ue000", "ǅ", "İ", 1e16, 18446744073709551615]


def paths(node, prefix=()):
    """Every key path in the document."""
    if isinstance(node, dict):
        for k, v in node.items():
            yield prefix + (k,)
            yield from paths(v, prefix + (k,))
    elif isinstance(node, list):
        for i, v in enumerate(node):
            yield prefix + (i,)
            yield from paths(v, prefix + (i,))


def at(doc, path):
    for k in path[:-1]:
        doc = doc[k]
    return doc, path[-1]


def mutate(doc):
    for _ in range(rng.choice([0, 0, 1, 2, 3, 5, 8])):
        every = list(paths(doc))
        if not every:
            break
        parent, key = at(doc, rng.choice(every))
        roll = rng.random()
        if roll < 0.6:
            parent[key] = rng.choice(ODD)
        elif roll < 0.8 and isinstance(parent, dict):
            del parent[key]
        elif isinstance(parent[key], list) and parent[key]:
            parent[key].append(copy.deepcopy(rng.choice(parent[key])))
        elif isinstance(parent[key], dict):
            parent[key][rng.choice(["extra", "receiptNo", "returnFileSec", "HpLossCF", "useForRefund"])] = rng.choice(ODD)
    return doc


def document():
    doc = copy.deepcopy(TEMPLATE)
    if rng.random() < 0.25:
        doc["personalInfo"]["pan"] = HUF
    if rng.random() < 0.2:
        doc["form24q"]["salaries"]["salary"].append({
            "nameOfEmployer": "SECOND EMPLOYER", "tanOfEmployer": rng.choice(TANS), "addressDetail": {},
            "salarys": {"salary": 500000, "valueOfPerquisites": 0}})
    if rng.random() < 0.15:
        doc["filingStatus"] = {"returnFileSec": rng.choice([17, 17.0, "17", 11]), "receiptNo": rng.choice(
            ["123456789012345", 123456789012345, "12345", "١٢٣٤٥٦٧٨٩٠١٢٣٤٥"]), "origRetFiledDate": rng.choice(
            ["2026-07-20", "2026-02-01", None, "bad"])}
        if rng.random() < 0.5:
            del doc["incDeductionsOthIncCPC"]
    if rng.random() < 0.1:
        doc["insights"]["salaries"] = copy.deepcopy(doc["form24q"]["salaries"])
        del doc["form24q"]["salaries"]
    if rng.random() < 0.1:
        doc["insights"]["incomeDeductionsOthersInc"] = [{"othSrcNatureDesc": "OTH", "othSrcOthAmount": "250.5"}]
        del doc["form26as"]["incomeDeductionsOthersInc"]
    if rng.random() < 0.1:
        doc["form26as"][rng.choice(["tcs", "scheduleTCS", "tdsOnOthThanSal26QC"])] = [{"amt": 1}]
    if rng.random() < 0.1:
        doc["scheduleCFL"]["CarryFwdLossDetail"].append({"AssessmentYear": rng.choice(["2017-18", "2019-20", "2025-26", "", "x"]),
                                                         "StcgLossCF": 5000, "HpLossCF": 100})
    return mutate(doc)


def encode(doc):
    roll = rng.random()
    if roll < 0.03:
        return b"{not json"
    if roll < 0.05:
        return json.dumps({"ITR": {}}).encode()
    if roll < 0.07:
        return json.dumps([doc]).encode()
    text = json.dumps(doc, ensure_ascii=rng.random() < 0.5)
    if roll < 0.1:
        return b"\xef\xbb\xbf" + text.encode()
    if roll < 0.13:
        return text.encode(rng.choice(["utf-16", "utf-16-le", "utf-16-be"]))
    if roll < 0.15:
        return text.encode(rng.choice(["utf-32", "utf-32-le", "utf-32-be"]))
    return text.encode()


def file_json(f):
    return {"pan": f.pan, "ay_label": f.ay_label, "identity": f.identity, "figures": f.figures.model_dump(),
            "filing": f.filing.model_dump() if f.filing else None, "warnings": f.warnings}


def attempt(make):
    try:
        return {"ok": make()}
    except ValueError as exc:
        return {"error": str(exc)}


KEPT = ("name", "first_name", "middle_name", "last_name", "dob", "aadhaar", "address", "bank_accounts", "salary",
        "other_income", "settled", "own_losses", "filing", "tds_credits", "challans", "verification")


def kept(inp):
    d = inp.model_dump()
    return {k: d[k] for k in KEPT}


def money(top=3e5):
    return rng.choice([0.0, 0.0, round(rng.uniform(0, top), 2), float(rng.randrange(0, int(top))), 1.0])


def return_input(earlier):
    doc = {"member_id": 1, "fy_label": "2025-26", "ay_label": rng.choice(["2026-27", "2026-27", "2025-26", "2031-32"]),
           "name": rng.choice(["", "TYPED NAME"]), "last_name": rng.choice(["", " ", "TYPED"]),
           "first_name": rng.choice(["", "T"]), "dob": rng.choice([None, "", "1980-01-01"]), "aadhaar": rng.choice(["", "x"]),
           "address": rng.choice([{}, {"line1": " ", "mobile": "9999999999"}, {"line1": "Typed", "email": ""},
                                  {"line1": "", "email": "typed@example.org"}]),
           "bank_accounts": rng.choice([[], [{"account_number": " 0000000001 ", "is_refund_account": rng.random() < 0.5}],
                                        [{"account_number": "77", "is_refund_account": True}]]),
           "salary": [{"employer_tan": rng.choice(TANS), "gross_salary": money(3e6), "tds": money(3e5),
                       "basic_salary": rng.choice([None, 100000.0]), "source": rng.choice(["", "prefill"]),
                       "employer_pin": rng.choice([None, 0, 999997]), "employer_city": rng.choice(["", "Typed"])}
                      for _ in range(rng.randrange(0, 3))],
           "other_income": {"savings_interest": rng.choice([0.0, 15000.0, 1.0]), "other_interest": money(),
                            "term_deposit_interest_override": rng.choice([None, 0.0, 60000.0]), "dividends": rng.choice([0.0, 9000.0])},
           "tds_credits": [{"tan": rng.choice(TANS + [" zzzz99999z "]), "section": rng.choice(["194A", " 194 a", "192A"]),
                            "tds": money(1e4), "source": rng.choice(["", "26AS", "prefill"])} for _ in range(rng.randrange(0, 3))],
           "challans": [{"bsr_code": "0000001", "date": "2026-06-20", "serial": rng.choice(["1234", "01234", "9"]),
                         "amount": money(3e4)} for _ in range(rng.randrange(0, 2))],
           "filing": {"kind": rng.choice(["original", "late", "revised"]), "receipt_no": rng.choice(["", "111111111111111"]),
                      "filed_on": rng.choice(["", "2026-07-01"])},
           "own_losses": rng.sample(["stcl", "ltcl"], rng.randrange(0, 3)),
           "verification": rng.choice([{}, {"father_name": ""}, {"place": "Test City", "father_name": "TYPED"}])}
    if earlier is not None and rng.random() < 0.4:
        doc["prefill"] = earlier.model_dump()
    return doc


out = {"files": []}
earlier = None
for _ in range(450):
    raw = encode(document())
    try:
        case = {"text": raw.decode()} if not raw.startswith(b"\xef\xbb\xbf") else {"hex": raw.hex()}
    except UnicodeDecodeError:
        case = {"hex": raw.hex()}
    try:
        f = prefill.parse_prefill(raw)
    except ValueError as exc:
        case["parsed"] = {"error": str(exc)}
        out["files"].append(case)
        continue
    case["parsed"] = {"ok": file_json(f)}
    case["before"] = return_input(earlier)
    inp = ReturnInput(**case["before"])
    case["notes"] = prefill.merge_prefill(inp, f)
    case["merged"] = kept(inp)
    ay = rng.choice(["2026-27", "2025-26", "", "x", "2026", "202", "2_26-27", "٢٠٢٦-27", "2026-2027", "2026-28"])
    case["ay"] = ay
    case["usable"] = attempt(lambda: [x.model_dump() for x in prefill.usable_losses(f.figures, ay)])
    case["wrong_year"] = attempt(lambda: prefill.wrong_year(f, ay))
    deposits, bonds = rng.choice([0.0, 60000.0, 59999.5]), rng.choice([0.0, 0.0, 1200.0, 1e6])
    losses = {"stcl": money(), "ltcl": rng.choice([0.0, 100000.0])}
    case["compare_in"] = {"deposits": deposits, "bonds": bonds, "losses": losses}
    rows = attempt(lambda: comparison.compare(inp, deposits=deposits, bonds=bonds, losses=losses))
    case["rows"] = rows
    if rows.get("ok"):
        row = rng.choice(rows["ok"])
        use = rng.choice(["ours", "theirs", "typed"])
        amount = rng.choice([None, -1.0, 0.0, 500.0, 70000.0])
        reason = rng.choice(["", "  ", "Bank statement differs"])
        case["settle_in"] = {"row": row, "use": use, "amount": amount, "reason": reason}
        case["settled"] = attempt(lambda: comparison.settle(inp, row, use, amount, reason, bonds))
        case["after"] = kept(inp)
        case["rows_after"] = attempt(lambda: comparison.compare(inp, deposits=deposits, bonds=bonds, losses=losses))
    if rng.random() < 0.3:
        earlier = f.figures
    out["files"].append(case)

Path(sys.argv[1]).write_text(json.dumps(out, ensure_ascii=False, separators=(",", ":")))
