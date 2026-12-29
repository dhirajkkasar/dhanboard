//! The inbox's reading of made-up emails, statement texts and locked PDFs, against what the
//! Python app recorded (`tools/parity/python/record_inbox.py`).

use std::collections::BTreeSet;

use dhan_importers::inbox::{
    MessageHeader, Opened, Person, attachments, distrust_reason, file_kind, find_member, mailbox,
    open_file, parse_header, recipients,
};
use jiff::civil::date;
use serde_json::Value;
use sha2::{Digest, Sha256};

fn cases() -> Value {
    let text = include_str!("../../../tools/parity/reference/inbox/cases.json");
    serde_json::from_str(text).expect("cases")
}

fn people() -> Vec<Person> {
    let p = |id, pan: &str, name: &str, born, addresses: &[&str]| Person {
        id,
        pan: pan.into(),
        name: name.into(),
        birth_date: born,
        addresses: addresses.iter().map(|a| (*a).to_owned()).collect(),
    };
    vec![
        p(
            1,
            "ABCPE1234F",
            "Asha Example",
            Some(date(1990, 1, 1)),
            &["asha@example.com"],
        ),
        p(
            2,
            "ABCPF1234G",
            "Ravi Example",
            Some(date(1988, 7, 15)),
            &["ravi@example.com"],
        ),
        p(
            3,
            "ABCHE1234F",
            "Ravi Example HUF",
            Some(date(2015, 3, 9)),
            &[],
        ),
        p(4, "XYZAB5678G", "Meera", None, &["meera@example.com"]),
        p(5, "AAAPA0000A", "Ana Mari\u{301}a", None, &[]),
        p(6, "BBBPB1111B", "दीपक", None, &[]),
    ]
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .expect("list")
        .iter()
        .map(|s| s.as_str().expect("text").to_owned())
        .collect()
}

/// A file name written as an RFC 2047 encoded word, which Python did not read.
static ENCODED_NAME: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r#"(?i)name\s*=\s*"?=\?"#).expect("pattern"));

#[test]
fn emails_read_as_python_reads_them() {
    let cases = cases();
    let mut differ = Vec::new();
    for (i, e) in cases["emails"]
        .as_array()
        .expect("emails")
        .iter()
        .enumerate()
    {
        let raw = hex::decode(e["raw"].as_str().expect("raw")).expect("hex");
        let h = parse_header(&format!("k{i}"), &raw, false);
        let mut got = serde_json::json!({
            "sender": h.sender,
            "subject": h.subject,
            "dkim": h.dkim_domains,
            "recipients": recipients(&raw),
            "attachments": attachments(&raw)
                .iter()
                .map(|a| serde_json::json!([a.filename, hex::encode(Sha256::digest(&a.content))]))
                .collect::<Vec<_>>(),
            "distrust": distrust_reason(&h, &["Asha@example.com".into(), "ravi@example.com".into()]),
        });
        // A date with no zone is local time to both; Python recorded it as "naive".
        got["received"] = match (&e["received"], h.received_at) {
            (Value::String(_), Some(_)) => e["received"].clone(),
            (_, at) => at.map_or(Value::Null, |t| t.as_second().into()),
        };
        let mut want = e.clone();
        want.as_object_mut().expect("case").shift_remove("raw");
        // Python lists an empty address for an empty group; it matches no member.
        want["recipients"] = strings(&want["recipients"])
            .into_iter()
            .filter(|a| !a.is_empty())
            .collect();
        // The owner's decision (migration log item 14): a file named by an encoded word is
        // taken, where Python skipped it. Python's files come in the same order, and each
        // one more is accounted for by an encoded name in the email.
        if got["attachments"] != want["attachments"] {
            let theirs = want["attachments"].as_array().expect("files");
            let ours = got["attachments"].as_array().expect("files");
            let mut left = theirs.iter().peekable();
            let mut more = 0;
            for a in ours {
                if left.peek() == Some(&a) {
                    left.next();
                } else {
                    more += 1;
                }
            }
            let encoded = ENCODED_NAME
                .find_iter(&String::from_utf8_lossy(&raw))
                .count();
            if left.peek().is_none() && more <= encoded {
                got["attachments"] = want["attachments"].clone();
            }
        }
        for key in [
            "sender",
            "subject",
            "dkim",
            "recipients",
            "attachments",
            "distrust",
            "received",
        ] {
            if got[key] != want[key] {
                differ.push(format!("{i} {key}: got {} want {}", got[key], want[key]));
            }
        }
    }
    assert!(
        differ.is_empty(),
        "{} differ:\n{}",
        differ.len(),
        differ.join("\n\n")
    );
}

#[test]
fn addresses_texts_and_members() {
    let cases = cases();
    for (raw, want) in cases["mailboxes"].as_object().expect("mailboxes") {
        assert_eq!(mailbox(raw), want.as_str().expect("text"), "{raw}");
    }
    for k in cases["kinds"].as_array().expect("kinds") {
        let (name, text) = (
            k["filename"].as_str().expect("name"),
            k["text"].as_str().expect("text"),
        );
        assert_eq!(
            file_kind(name, text),
            k["kind"].as_str(),
            "{name}: {text:?}"
        );
    }
    let people = people();
    for m in cases["members"].as_array().expect("members") {
        let opened = Opened {
            content: Vec::new(),
            text: m["text"].as_str().expect("text").to_owned(),
            password_owners: m["owners"]
                .as_array()
                .expect("owners")
                .iter()
                .filter_map(Value::as_i64)
                .collect(),
        };
        let got = find_member(
            &opened,
            &people,
            &strings(&m["to"]),
            m["subject"].as_str().expect("subject"),
        );
        let mut want = match m["member"].as_i64() {
            Some(id) => Ok(id),
            None => Err(m["why"].as_str().expect("why")),
        };
        // The owner's decision (migration log item 16): a password no longer names the member
        // of a file that prints someone else's PAN.
        let text = m["text"].as_str().expect("text");
        if text.contains("PAN : ZZZPZ9999Z") && want.is_ok() {
            want = Err("it belongs to a PAN that is not in the tracker");
        }
        assert_eq!(got, want, "{m}");
    }
    for (name, want) in cases["locked"].as_object().expect("locked") {
        let path = format!(
            "{}/../../tools/parity/reference/inbox/{name}.pdf",
            env!("CARGO_MANIFEST_DIR")
        );
        let content = std::fs::read(path).expect("fixture");
        let opened = open_file(
            &format!("{name}.pdf"),
            &content,
            &people,
            Some("camsmadeup"),
        )
        .expect(name);
        let owners: BTreeSet<i64> = want["owners"]
            .as_array()
            .expect("owners")
            .iter()
            .filter_map(Value::as_i64)
            .collect();
        assert_eq!(opened.password_owners, owners, "{name}");
        assert_eq!(opened.text, want["text"].as_str().expect("text"), "{name}");
        let again = open_file("x.pdf", &opened.content, &[], None).expect("unlocked");
        assert_eq!(again.text, opened.text);
    }
    let _ = MessageHeader {
        key: String::new(),
        sender: String::new(),
        subject: String::new(),
        received_at: None,
        dkim_domains: Vec::new(),
        sent_from_here: false,
        may_have_file: false,
    };
}

#[test]
fn hostile_inputs_stay_fast() {
    let start = std::time::Instant::now();
    let nested = format!(
        "mx.google.com; {}dkim=pass header.d=x.example{}",
        "(".repeat(100_000),
        ")".repeat(100_000)
    );
    assert_eq!(
        dhan_importers::inbox::dkim_domains(&[nested]),
        Vec::<String>::new()
    );
    let deep = format!(
        "mx.google.com; {}dkim=pass header.d=x.example{}",
        "(".repeat(1000),
        ")".repeat(1000)
    );
    assert_eq!(
        dhan_importers::inbox::dkim_domains(&[deep]),
        Vec::<String>::new(),
        "a comment hides the result"
    );
    let lines = "Holder name: x\n".repeat(200_000);
    let opened = Opened {
        content: Vec::new(),
        text: lines,
        password_owners: BTreeSet::new(),
    };
    assert!(find_member(&opened, &people(), &[], "").is_err());
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
}
