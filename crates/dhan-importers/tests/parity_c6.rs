//! NPS statement PDFs, fixed deposit advices and contract notes read as the Python app reads
//! them: their pages with variations, recorded by `tools/parity/python/record_c6_cases.py`,
//! and the made-up PDFs themselves, read whole.

mod common;

use common::{Tally, f, folder, pages_of, recording, text_of, txn};
use dhan_importers::{
    Bank, ContractNoteImporter, FdAdviceImporter, ImportOptions, ImportResult, Registry,
    ZerodhaNote, parse_nps_pages,
};
use serde_json::{Value, json};

const FOLDER: &str = "c6";

fn outcome(r: &ImportResult) -> Value {
    json!({
        "source": r.source.as_str(),
        "transactions": r.transactions.iter().map(txn).collect::<Vec<_>>(),
        "closing_units": r.closing_units.iter().map(|c| json!({
            "name": c.name, "day": c.day.to_string(), "units": f(c.units),
        })).collect::<Vec<_>>(),
        "deposit": r.deposit.as_ref().map(|d| json!({
            "bank": d.bank, "account": d.account, "principal_inr": f(d.principal_inr),
            "rate_pct": f(d.rate_pct), "start_date": d.start_date.to_string(),
            "maturity_date": d.maturity_date.to_string(), "maturity_inr": f(d.maturity_inr),
            "compounding": d.compounding.as_str(),
        })),
        "errors": r.errors, "warnings": r.warnings, "notices": r.notices,
    })
}

#[test]
fn nps_deposit_and_contract_note_pdfs_read_as_python_reads_them() {
    let (bases, cases) = recording(&folder(FOLDER));
    let registry = Registry::standard();
    let mut tally = Tally::default();
    for (n, case) in cases.iter().enumerate() {
        let kind = case["importer"].as_str().expect("importer");
        let result = if let Some(file) = case["pdf"].as_str() {
            let data = std::fs::read(folder(FOLDER).join(file)).expect("pdf");
            registry
                .get(kind, "pdf", &ImportOptions::default())
                .expect("registered")
                .parse(&data)
        } else {
            let base = &bases[case["base"].as_str().expect("base")];
            let edits = case["edits"].as_array().expect("edits");
            let bank = match kind {
                "sbi_fd" => Some(Bank::Sbi),
                "icici_fd" => Some(Bank::Icici),
                "hdfc_fd" => Some(Bank::Hdfc),
                _ => None,
            };
            if let Some(bank) = bank {
                let pages = pages_of(base, &[]);
                let mut text = pages
                    .iter()
                    .map(|p| p.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                if let Some(lines) = edits.first() {
                    text = text_of(&Value::String(text), lines[1].as_array().expect("edits"));
                }
                FdAdviceImporter::new(bank).parse_text(Some(&text))
            } else if kind == "nps" {
                parse_nps_pages(&pages_of(base, edits))
            } else {
                ContractNoteImporter::new(ZerodhaNote).parse_pages(Some(&pages_of(base, edits)))
            }
        };
        tally.check(n, case, !result.errors.is_empty(), || outcome(&result));
    }
    tally.finish(1701);
}
