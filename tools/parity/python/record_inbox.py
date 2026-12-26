"""Records what the Python inbox makes of made-up emails and statement texts, for
crates/dhan-importers' inbox parity test. Every name, PAN and address is made up: people
have example.com addresses, and providers send from their noreply addresses. Run from
the Python backend:
    PYTHONPATH=.:/path/to/tools/parity/python uv run --frozen python record_inbox.py OUT_DIR
"""
import hashlib
import json
import random
import sys
from datetime import date
from email.message import EmailMessage
from email.mime.application import MIMEApplication
from email.mime.multipart import MIMEMultipart
from email.mime.text import MIMEText
from email.utils import parsedate_to_datetime

from app.services.inbox import identify, mailbox as mb, message


def build(rng, i):
    root = MIMEMultipart("mixed")
    sender = rng.choice(["noreply@camsonline.com", "noreply@cdslstatement.com", "noreply@mailer.paasa.co",
                         "Ravi@example.com", "someone@example.com", "noreply@sub.reportsmailer.zerodha.net"])
    root["From"] = rng.choice([sender, f'"Statements Desk" <{sender}>', f"=?utf-8?q?St=C3=A9ments?= <{sender}>"])
    root["To"] = rng.choice(["asha@example.com", "Asha <ASHA@example.com>, ravi@example.com",
                             "undisclosed-recipients:;", "family: ravi@example.com, meera@example.com;"])
    root["Subject"] = rng.choice(["Your CAS for May", "=?utf-8?b?WW91ciBzdGF0ZW1lbnQ=?=", "Monthly\n statement  for\tRavi",
                                  "Re: Paasa order", ""])
    root["Date"] = rng.choice(["Tue, 05 May 2026 10:11:12 +0530", "5 May 2026 04:00:00 -0700", "Wed, 06 May 2026 23:59:59 GMT",
                               "not a date"])
    good = "mx.google.com;\r\n       dkim=pass header.i=@camsonline.com header.s=s1 header.b=abc;\r\n       spf=pass"
    for value in rng.sample([good, "mx.google.com; dkim=pass header.d=cdslstatement.com", "mx.google.com; dkim=fail header.d=x.com",
                             'mx.google.com; dkim=pass (comment "dkim=pass header.d=paasa.co") header.d=mailer.paasa.co',
                             "evil.example; dkim=pass header.d=camsonline.com", "mx.google.com; dkim=pass header.d=(a"], rng.randint(0, 2)):
        root["Authentication-Results"] = value
    root.attach(MIMEText(rng.choice(["Please find attached.", "BUY TSLA\nHello, here is a summary of your recent buy order for TSLA"]),
                         "plain"))
    for _ in range(rng.randint(0, 3)):
        kind = rng.choice(["pdf", "csv", "rfc2231", "q", "eml", "nested", "txt", "noname"])
        payload = bytes(rng.randrange(256) for _ in range(rng.randint(0, 40)))
        if kind == "pdf":
            part = MIMEApplication(payload, "pdf")
            part.add_header("Content-Disposition", "attachment", filename=rng.choice(["CAS May.pdf", "stmt  2026\t05.PDF"]))
        elif kind == "csv":
            part = MIMEText("Symbol,Trade_Type,Trade_ID\nTCS,buy,1\n", "csv", "utf-8")
            part.add_header("Content-Disposition", "attachment", filename="tradebook.csv")
        elif kind == "rfc2231":
            part = MIMEApplication(payload, "pdf")
            part.add_header("Content-Disposition", "attachment", filename=("utf-8", "", "état.pdf"))
        elif kind == "q":
            part = MIMEApplication(payload, "pdf")
            part["Content-Disposition"] = 'attachment; filename="=?utf-8?b?c3RtdC5wZGY=?="'
        elif kind == "eml":
            inner = MIMEMultipart()
            inner["Subject"] = "fwd"
            att = MIMEApplication(b"%PDF-inner", "pdf")
            att.add_header("Content-Disposition", "attachment", filename="inner.pdf")
            inner.attach(att)
            part = MIMEApplication(inner.as_bytes(), "octet-stream")
            part.add_header("Content-Disposition", "attachment", filename="forwarded.eml")
        elif kind == "nested":
            inner = MIMEMultipart()
            att = MIMEApplication(b"a,b\n1,2\n", "octet-stream")
            att.add_header("Content-Disposition", "attachment", filename="nested.csv")
            inner.attach(att)
            from email.mime.message import MIMEMessage
            part = MIMEMessage(inner)
        elif kind == "txt":
            part = MIMEText("SELL AAPL\nThis is a summary of your recent sell order for AAPL", "plain")
        else:
            part = MIMEApplication(payload, "octet-stream")
        root.attach(part)
    return root.as_bytes()


GOOD = b"Authentication-Results: mx.google.com; dkim=pass header.d=cdslstatement.com\r\n"
PAASA = b"BUY TSLA  \r\nHello, here is a summary of your recent buy order for TSLA\r\n"
HANDMADE = [
    GOOD + b"From: evil@example.com\r\nFrom: noreply@cdslstatement.com\r\nSubject: a\r\nSubject: b\r\n\r\nhi\r\n",
    GOOD + b"From: noreply@cdslstatement.com, evil@example.com\r\n\r\nhi\r\n",
    GOOD + b"From: Name x@y <noreply@cdslstatement.com>\r\n\r\nhi\r\n",
    GOOD + b"From: A <evil@example.com> <noreply@cdslstatement.com>\r\n\r\nhi\r\n",
    GOOD + b"From: \"Desk, CDSL\" <noreply@cdslstatement.com>\r\n\r\nhi\r\n",
    GOOD + b"From: noreply@cdslstatement.com (CDSL)\r\n\r\nhi\r\n",
    b"From: noreply@cdslstatement.com\r\nDate: Tue, 05 May 2026 10:11:12\r\n\r\nhi\r\n",
    b"From: noreply@cdslstatement.com\r\nDate: Tue, 05 May 2026 10:11:12 -0000\r\n\r\nhi\r\n",
    b"From: noreply@cdslstatement.com\r\nDate: Tue, 05 May 2026 10:11:12 IST\r\n\r\nhi\r\n",
    b"From: noreply@cdslstatement.com\r\nDate: Tue, 05 May 2026 10:11:12 EST\r\n\r\nhi\r\n",
    b"From: noreply@cdslstatement.com\r\nDate: Tue, 31 Feb 2026 10:11:12 +0530\r\n\r\nhi\r\n",
    b"From: noreply@cdslstatement.com\r\nDate: Tue, 05 May 2026 10:11:12 +5030\r\n\r\nhi\r\n",
    b"From: noreply@cdslstatement.com\r\nDate: Tue, 05 May 2026 10:11:12 +0530\r\nDate: Wed, 06 May 2026 10:11:12 +0530\r\n\r\nhi\r\n",
    b"From: noreply@mailer.paasa.co\r\n\r\n" + PAASA,
    b"From: noreply@mailer.paasa.co\r\nContent-Type: text\r\n\r\n" + PAASA,
    b"From: noreply@mailer.paasa.co\r\nContent-Type: text/plain; charset=us-ascii\r\n\r\nBUY TSLA \xc3\xa9\r\nsummary of your recent buy order for TSLA\r\n",
    b"From: noreply@mailer.paasa.co\r\nContent-Type: text/plain; charset=iso-8859-1\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nBUY TSLA  =E9 \r\nsummary of your recent buy order for TSLA=\r\n done\r\n",
    (b"From: noreply@cdslstatement.com\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=XX\r\n\r\n--XX\r\n"
     b"Content-Type: application/pdf; name=\"=?UTF-8?B?c3TDpHRlbWVudC5wZGY=?=\"\r\n"
     b"Content-Disposition: attachment; filename*=UTF-8''st%C3%A4tement.pdf\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0x\r\n"
     b"--XX\r\nContent-Type: application/pdf\r\nX-Note: username= =?utf-8?q?x?=\r\nContent-Disposition: attachment; filename=\"plain.pdf\"\r\n\r\n%PDF-raw\r\n"
     b"--XX\r\nContent-Type: application/pdf; name=\"=?utf-8?b?bmFtZS5wZGY=?=\"\r\n\r\n%PDF-n\r\n"
     b"--XX\r\nContent-Type: text/csv; charset=utf-8\r\nContent-Disposition: attachment; filename=qp.csv\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n"
     b"Symbol,Trade_Type   \r\nTCS,b=\r\nuy,=3D1  \r\n=\r\n--XX\r\n"
     b"Content-Type: text/csv\r\nContent-Disposition: attachment; filename=end.csv\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\na,b =\r\n--XX--\r\n"),
]


def received(raw):
    from email import message_from_bytes, policy
    msg = message_from_bytes(raw, policy=policy.compat32)
    try:
        d = parsedate_to_datetime(msg["Date"])
    except (TypeError, ValueError):
        return None
    return int(d.timestamp()) if d.tzinfo is not None else "naive"


PEOPLE = [
    identify.Person(1, "ABCPE1234F", "Asha Example", date(1990, 1, 1), ("asha@example.com",)),
    identify.Person(2, "ABCPF1234G", "Ravi Example", date(1988, 7, 15), ("ravi@example.com",)),
    identify.Person(3, "ABCHE1234F", "Ravi Example HUF", date(2015, 3, 9), ()),
    identify.Person(4, "XYZAB5678G", "Meera", None, ("meera@example.com",)),
    identify.Person(5, "AAAPA0000A", "Ana Mari\u0301a", None, ()),
    identify.Person(6, "BBBPB1111B", "दीपक", None, ()),
]

TEXTS = [
    "Consolidated Account Statement\nCDSL Demat Account\nPAN: ABCPE1234F",
    "Opening Unit Balance  Folio No: 123\nInvestor: Ravi Example",
    "NPS Transaction Statement\nSubscriber Name : Mrs. Asha Example",
    "Holder's Name: Ravi Example HUF\nfixed deposit HDFC Bank",
    "Customer Name - Meera Kumari\nState Bank of India term deposit",
    "Name Customer Number\nRAVI EXAMPLE 12345678\nfixed deposit state bank of india",
    "Asha Example Primary Customer ID 12345\nICICI Bank Fixed Deposit",
    "Name and Holding pattern Meera Single\nDeposit Confirmation/Renewal Advice",
    "Contract Note  Trade No 55 Zerodha Broking",
    "PAN : ZZZPZ9999Z statement",
    "Member ID / Name : DLCPM00000000 / Ravi Example\nPassbook Employees Provident Fund",
    "Weekly Snapshot Direct Investing for Asha Example and Ravi Example",
    "Consolidated Transaction Statement (COTS)",
    "statement for Meera\nconsolidated account statement summary of holdings as on during the period",
    "Depositor's name: Dr. Ravi\nterm deposit icici bank",
    "plain text naming nobody",
    "Subscriber name: Asha Example and Ravi Example",
    "Subscriber Name : Ana Mari\u0301a",
    "Holder name: दीपक",
    "statement for दीपक and दीपकजी",
    "Holder name: x\nHolder name: x\nHolder name: Meera",
]
CSVS = [
    "Date Acquired,Date Sold or Transferred,Qty\n1,2,3", '"Date acquired","Cost Basis","Share Source"\n',
    "TradeID,TransactionType,TradePrice\n", "symbol,trade_type,trade_id\n", "NPS Transaction Statement for x\n",
    "Account\nProduct : PPF Account\n", "<b>Symbol</b>,Trade_Type,Trade_ID", "\ufeffnothing,here\n", "",
]


def main(out_dir):
    rng = random.Random(11)
    emails = []
    for i in range(300):
        raw = build(rng, i)
        h = mb.parse_header(f"k{i}", raw)
        emails.append({
            "raw": raw.hex(),
            "sender": h.sender, "subject": h.subject, "received": received(raw), "dkim": list(h.dkim_domains),
            "recipients": message.recipients(raw),
            "attachments": [[a.filename, hashlib.sha256(a.content).hexdigest()] for a in message.attachments(raw)],
            "distrust": message.distrust_reason(h, ["Asha@example.com", "ravi@example.com"]),
        })
    for i, raw in enumerate(HANDMADE):
        h = mb.parse_header(f"h{i}", raw)
        emails.append({
            "raw": raw.hex(), "sender": h.sender, "subject": h.subject, "received": received(raw), "dkim": list(h.dkim_domains),
            "recipients": message.recipients(raw),
            "attachments": [[a.filename, hashlib.sha256(a.content).hexdigest()] for a in message.attachments(raw)],
            "distrust": message.distrust_reason(h, ["Asha@example.com", "ravi@example.com"]),
        })
    addresses = ["noreply@GoogleMail.com", " x@example.com ", "nodomain", "Ünïcode@example.com"]
    kinds = [{"filename": "s.pdf", "text": t, "kind": identify.file_kind("s.pdf", t)} for t in TEXTS]
    kinds += [{"filename": "s.csv", "text": t, "kind": identify.file_kind("s.csv", t)} for t in CSVS]
    kinds += [{"filename": "o.txt", "text": t, "kind": identify.file_kind("o.txt", t)}
              for t in ["BUY TSLA\nsummary of your recent buy order for TSLA", "nothing"]]
    members = []
    for t in TEXTS:
        for owners in [frozenset(), frozenset({2})]:
            for to, subject in [([], ""), (["meera@example.com"], ""), (["ravi@example.com"], "For Asha Example")]:
                got = identify.find_member(identify.Opened(b"", t, owners), PEOPLE, to, subject)
                members.append({"text": t, "owners": sorted(owners), "to": to, "subject": subject, "member": got[0], "why": got[1]})
    locked = {}
    for name in ["rc4", "aes128", "aes256"]:
        content = open(f"{out_dir}/{name}.pdf", "rb").read()
        o = identify.open_file(f"{name}.pdf", content, PEOPLE, "camsmadeup")
        locked[name] = {"owners": sorted(o.password_owners), "text": o.text}
    json.dump({"emails": emails, "mailboxes": {a: message.mailbox(a) for a in addresses}, "kinds": kinds,
               "members": members, "locked": locked}, open(f"{out_dir}/cases.json", "w"), ensure_ascii=False, indent=0)


if __name__ == "__main__":
    main(sys.argv[1])
