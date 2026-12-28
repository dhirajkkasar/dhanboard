//! The inbox's reading where the owner asked for Python's to be fixed
//! (docs/migration-log.md, "Python behaviour to confirm with the owner"), by item number.

use dhan_importers::inbox::{
    Opened, Person, attachments, distrust_reason, find_member, parse_header,
};
use jiff::civil::date;

fn email(extra: &str, from: &str, signed: &str) -> Vec<u8> {
    format!(
        "{extra}Authentication-Results: mx.google.com;\r\n       dkim=pass header.i=@{signed} header.s=s1 header.b=abc\r\nFrom: Statements <{from}>\r\nSubject: Your statement\r\nDate: Mon, 18 May 2026 10:00:00 +0530\r\n\r\n"
    )
    .into_bytes()
}

#[test]
fn item_15_mail_fetched_from_another_account_is_not_trusted() {
    let own = ["asha@example.com".to_owned()];
    let direct = parse_header("k1", &email("", "asha@example.com", "example.com"), false);
    assert_eq!(distrust_reason(&direct, &own), None);
    let fetched = parse_header(
        "k2",
        &email(
            "X-Gmail-Fetch-Info: someone@example.com 1 pop.example.com 995 someone\r\n",
            "asha@example.com",
            "example.com",
        ),
        false,
    );
    assert_eq!(
        distrust_reason(&fetched, &own),
        Some("the sender's signature could not be verified")
    );
}

#[test]
fn item_17_a_members_address_needs_its_own_domains_signature() {
    let own = ["asha@example.com".to_owned()];
    let exact = parse_header("k1", &email("", "asha@example.com", "example.com"), false);
    assert_eq!(distrust_reason(&exact, &own), None);
    let sub = parse_header(
        "k2",
        &email("", "asha@example.com", "mail.example.com"),
        false,
    );
    assert_eq!(
        distrust_reason(&sub, &own),
        Some("the sender's signature could not be verified")
    );
}

#[test]
fn item_14_a_file_named_by_an_encoded_word_is_taken() {
    let raw = "From: asha@example.com\r\nSubject: s\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"b\"\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nhello\r\n--b\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"=?utf-8?b?w6l0YXQucGRm?=\"\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0x\r\n--b--\r\n";
    let files = attachments(raw.as_bytes());
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].filename, "état.pdf");
    assert_eq!(files[0].content, b"%PDF-1");
}

#[test]
fn item_16_a_password_does_not_name_the_member_of_someone_elses_file() {
    let people = [Person {
        id: 1,
        pan: "ABCPE1234F".into(),
        name: "Asha Example".into(),
        birth_date: Some(date(1990, 1, 1)),
        addresses: vec!["asha@example.com".into()],
    }];
    let opened = |text: &str| Opened {
        content: Vec::new(),
        text: text.into(),
        password_owners: std::collections::BTreeSet::from([1]),
    };
    assert_eq!(
        find_member(&opened("PAN : ZZZPZ9999Z statement"), &people, &[], ""),
        Err("it belongs to a PAN that is not in the tracker")
    );
    assert_eq!(
        find_member(&opened("PAN : ABCPE1234F statement"), &people, &[], ""),
        Ok(1)
    );
    assert_eq!(find_member(&opened("a statement"), &people, &[], ""), Ok(1));
}

#[test]
fn item_14_a_decoded_name_carries_no_tricks() {
    // "cas" RIGHT-TO-LEFT OVERRIDE "fdp.exe.pdf", with a path, encoded.
    let raw = "From: asha@example.com\r\nSubject: s\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"b\"\r\n\r\n--b\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"=?utf-8?b?Li4vY2Fz4oCuZmRwLmV4ZS5wZGY=?=\"\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0x\r\n--b--\r\n";
    let files = attachments(raw.as_bytes());
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].filename, ".._casfdp.exe.pdf");
}
