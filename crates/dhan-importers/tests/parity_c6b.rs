//! EPF passbooks and Paasa's order emails and weekly snapshots read as the Python app reads
//! them: their texts with variations, recorded by `tools/parity/python/record_c6b_cases.py`,
//! and the made-up PDFs themselves, read whole.

mod common;

use common::{Tally, day, f, folder, recording, text_of, txns, validation};
use dhan_importers::{
    EpfImporter, EpfPassbook, ImportOptions, Importer, PaasaOrderImporter, PaasaSnapshotImporter,
    Registry, parse_epf_text, parse_paasa_snapshot_text,
};
use serde_json::{Value, json};

const FOLDER: &str = "c6b";

fn passbook(book: &EpfPassbook) -> Value {
    let r = &book.result;
    json!({
        "source": r.source.as_str(), "transactions": txns(r), "errors": r.errors,
        "warnings": r.warnings, "notes": r.notes,
        "epf_closing": r.epf_closing.as_ref().map(|c| json!({
            "account": c.account, "day": c.day.to_string(), "epf_inr": f(c.epf_inr),
            "pension_inr": f(c.pension_inr), "with_interest": c.with_interest,
        })),
        "member_id": book.member_id, "establishment_name": book.establishment_name,
        "print_date": day(book.print_date),
        "grand_total_emp_deposit": f(book.grand_total_emp_deposit),
        "grand_total_er_deposit": f(book.grand_total_er_deposit),
    })
}

fn paasa(
    importer: &dyn Importer,
    file: &[u8],
    months: &Result<Vec<String>, String>,
) -> (bool, Value) {
    let r = importer.parse(file);
    let v = importer.validate(&r);
    let out = json!({
        "source": r.source.as_str(), "transactions": txns(&r), "errors": r.errors,
        "warnings": r.warnings,
        "account": r.account.iter().map(|a| json!({
            "isin": a.isin, "name": a.name, "day": a.day.to_string(), "units": f(a.units),
        })).collect::<Vec<_>>(),
        "period_end": day(r.period_end), "validate": validation(&v),
        // Where Python stopped, a date out of range.
        "months": months.as_ref().map_or_else(|_| json!({"crash": "OverflowError"}), |m| json!(m)),
    });
    (!r.errors.is_empty(), out)
}

#[test]
fn epf_passbooks_and_paasa_files_read_as_python_reads_them() {
    let (bases, cases) = recording(&folder(FOLDER));
    let registry = Registry::standard();
    let mut tally = Tally::default();
    for (n, case) in cases.iter().enumerate() {
        let kind = case["importer"].as_str().expect("importer");
        let file = case["pdf"]
            .as_str()
            .map(|name| std::fs::read(folder(FOLDER).join(name)).expect("pdf"));
        let text = || {
            let base = &bases[case["base"].as_str().expect("base")];
            text_of(base, case["edits"].as_array().expect("edits"))
        };
        let (failed, got) = match kind {
            "epf" => {
                let book =
                    file.map_or_else(|| parse_epf_text(&text()), |data| EpfImporter::read(&data));
                (!book.result.errors.is_empty(), passbook(&book))
            }
            "paasa_order" => {
                let options = ImportOptions {
                    filename: String::new(),
                    user_inputs: case["user_inputs"].as_str().map(str::to_owned),
                };
                let data = text().into_bytes();
                let importer = registry.get(kind, "txt", &options).expect("registered");
                paasa(
                    importer.as_ref(),
                    &data,
                    &PaasaOrderImporter::required_months(&data),
                )
            }
            _ => {
                if let Some(data) = file {
                    paasa(&PaasaSnapshotImporter, &data, &Ok(Vec::new()))
                } else {
                    let snapshot = SnapshotText(parse_paasa_snapshot_text(&text()));
                    paasa(&snapshot, b"", &Ok(Vec::new()))
                }
            }
        };
        tally.check(n, case, failed, || got);
    }
    tally.finish(2500);
}

/// A snapshot already read, so its text can be checked through `parse` and `validate`.
struct SnapshotText(dhan_importers::ImportResult);

impl Importer for SnapshotText {
    fn source(&self) -> dhan_importers::Source {
        PaasaSnapshotImporter.source()
    }
    fn asset_type(&self) -> dhan_domain::AssetType {
        PaasaSnapshotImporter.asset_type()
    }
    fn format(&self) -> dhan_importers::Format {
        PaasaSnapshotImporter.format()
    }
    fn parse(&self, _: &[u8]) -> dhan_importers::ImportResult {
        self.0.clone()
    }
    fn validate(&self, result: &dhan_importers::ImportResult) -> dhan_importers::Validation {
        PaasaSnapshotImporter.validate(result)
    }
}
