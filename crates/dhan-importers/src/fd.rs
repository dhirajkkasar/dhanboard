//! Fixed deposit advices from HDFC, ICICI and SBI: one PDF, one deposit
//! (`app/importers/fd_advice_importer.py`).

use std::sync::LazyLock;

use dhan_domain::{AssetType, Compounding, TxnType, sha256_hex};
use dhan_pdf::Pdf;
use dhan_pytext::{
    self as pytext, float_or_error, py_regex, round_to_int, strptime, thousands, thousands_2,
};
use jiff::civil::Date;
use regex::Regex;

use crate::importer::{ImportOptions, Importer};
use crate::result::{Format, ImportResult, ParsedDeposit, ParsedTransaction, Source};
use crate::zerodha::civil;

/// Banks round and count days a little differently, so an exact match cannot be expected.
pub const MATURITY_TOLERANCE: f64 = 0.001;

/// Why a deposit could not be read.
enum Unread {
    /// The layout is not the one known, or a value is not a date or a number.
    Layout,
    /// The deposit pays out its interest along the way.
    PaysOutInterest,
}

fn amount(text: &str) -> Result<f64, Unread> {
    float_or_error(&text.replace(',', "")).map_err(|_| Unread::Layout)
}

fn rate(text: &str) -> Result<f64, Unread> {
    float_or_error(text).map_err(|_| Unread::Layout)
}

/// `dd/mm/yyyy`, or with dashes.
fn day(text: &str) -> Result<Date, Unread> {
    let t = strptime(&text.replace('-', "/"), "%d/%m/%Y").map_err(|_| Unread::Layout)?;
    civil(t.year, t.month, t.day).ok_or(Unread::Layout)
}

/// One bank's advice layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bank {
    Sbi,
    Icici,
    Hdfc,
}

impl Bank {
    fn name(self) -> &'static str {
        match self {
            Bank::Sbi => "SBI",
            Bank::Icici => "ICICI",
            Bank::Hdfc => "HDFC",
        }
    }

    fn source(self) -> Source {
        match self {
            Bank::Sbi => Source::SbiFd,
            Bank::Icici => Source::IciciFd,
            Bank::Hdfc => Source::HdfcFd,
        }
    }

    /// The deposit, `Ok(None)` when the layout is not the one known.
    fn read(self, text: &str) -> Result<Option<ParsedDeposit>, Unread> {
        match self {
            Bank::Sbi => read_sbi(text),
            Bank::Icici => read_icici(text),
            Bank::Hdfc => read_hdfc(text),
        }
    }
}

fn deposit(
    bank: Bank,
    account: &str,
    principal: f64,
    rate_pct: f64,
    start_date: Date,
    maturity_date: Date,
    maturity_inr: f64,
) -> ParsedDeposit {
    ParsedDeposit {
        bank: bank.name().to_owned(),
        account: account.to_owned(),
        principal_inr: principal,
        rate_pct,
        start_date,
        maturity_date,
        maturity_inr,
        compounding: Compounding::Quarterly,
    }
}

fn read_sbi(text: &str) -> Result<Option<ParsedDeposit>, Unread> {
    // The table's cells wrap, so the amounts are on the line below the dates.
    static ROW: LazyLock<Regex> = LazyLock::new(|| {
        py_regex(
            r"(?m)^(\d{11,17}) .*?([\d.]+)% INR (\d\d/\d\d/\d{4}) (\d\d/\d\d/\d{4}) INR\n.*?([\d,]+\.\d\d) ([\d,]+\.\d\d)$",
        )
    });
    static SPECIAL: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"(?i)e-Special Term Deposit Advice"));
    let Some(m) = ROW.captures(text) else {
        return Ok(None);
    };
    if !SPECIAL.is_match(text) {
        return Err(Unread::PaysOutInterest);
    }
    Ok(Some(deposit(
        Bank::Sbi,
        m[1].trim_start_matches('0'),
        amount(&m[5])?,
        rate(&m[2])?,
        day(&m[3])?,
        day(&m[4])?,
        amount(&m[6])?,
    )))
}

fn read_icici(text: &str) -> Result<Option<ParsedDeposit>, Unread> {
    static PLAN: LazyLock<Regex> = LazyLock::new(|| py_regex(r"Deposit Type : (.+)"));
    static FIELDS: LazyLock<[Regex; 6]> = LazyLock::new(|| {
        [
            r"Account No\. : (\d+)",
            r"Principal Amount : \D{0,3}([\d,]+\.\d\d)",
            r"Rate of Interest : ([\d.]+) ?%",
            r"Value Date : (\d\d-\d\d-\d{4})",
            r"Maturity Date : (\d\d-\d\d-\d{4})",
            r"Maturity Amount\*? : \D{0,3}([\d,]+\.\d\d)",
        ]
        .map(py_regex)
    });
    let field = |re: &Regex| re.captures(text).map(|m| m[1].to_owned());
    let plan = field(&PLAN);
    let found: Vec<Option<String>> = FIELDS.iter().map(field).collect();
    let (
        Some(plan),
        [
            Some(account),
            Some(principal),
            Some(rate_pct),
            Some(start),
            Some(end),
            Some(maturity),
        ],
    ) = (plan, found.as_slice())
    else {
        return Ok(None);
    };
    let plan = pytext::lower(&plan);
    if !plan.contains("cumulative") || plan.contains("non") {
        return Err(Unread::PaysOutInterest);
    }
    Ok(Some(deposit(
        Bank::Icici,
        account,
        amount(principal)?,
        rate(rate_pct)?,
        day(start)?,
        day(end)?,
        amount(maturity)?,
    )))
}

fn read_hdfc(text: &str) -> Result<Option<ParsedDeposit>, Unread> {
    static ROW: LazyLock<Regex> = LazyLock::new(|| {
        py_regex(
            r"(?m)^([\d,]+\.\d\d) (\d\d ?[A-Za-z]{3} ?\d{4}) .*? ([\d.]+) (\d\d ?[A-Za-z]{3} ?\d{4}) ([\d,]+\.\d\d)$",
        )
    });
    static ACCOUNT: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"Deposit ?Account(?: ?Number)? (\d+)"));
    // One of the layouts does not print it.
    static KIND: LazyLock<Regex> = LazyLock::new(|| py_regex(r"Deposit Type (.+)"));
    let (Some(m), Some(account)) = (ROW.captures(text), ACCOUNT.captures(text)) else {
        return Ok(None);
    };
    if let Some(kind) = KIND.captures(text)
        && !pytext::upper(&kind[1]).contains("REINVEST")
    {
        return Err(Unread::PaysOutInterest);
    }
    let date = |at: usize| -> Result<Date, Unread> {
        let t = strptime(&m[at].replace(' ', ""), "%d%b%Y").map_err(|_| Unread::Layout)?;
        civil(t.year, t.month, t.day).ok_or(Unread::Layout)
    };
    let (start, end) = (date(2)?, date(4)?);
    Ok(Some(deposit(
        Bank::Hdfc,
        &account[1],
        amount(&m[1])?,
        rate(&m[3])?,
        start,
        end,
        amount(&m[5])?,
    )))
}

/// `compute_fd_maturity`, quarterly: `P(1 + r/4)^(4t)`. `None` where Python's `**` raised
/// (`OverflowError` when a finite power overflows); an overflow in the final product is
/// `inf`, as in Python, and passes the check unremarked.
fn expected_maturity(deposit: &ParsedDeposit, years: f64) -> Option<f64> {
    debug_assert_eq!(deposit.compounding, Compounding::Quarterly);
    let base = 1.0 + deposit.rate_pct / 100.0 / 4.0;
    let power = base.powf(4.0 * years);
    if base.is_finite() && !power.is_finite() {
        return None;
    }
    Some(deposit.principal_inr * power)
}

/// Reads one bank's fixed deposit advice.
#[derive(Clone, Copy, Debug)]
pub struct FdAdviceImporter {
    bank: Bank,
}

impl FdAdviceImporter {
    pub fn new(bank: Bank) -> FdAdviceImporter {
        FdAdviceImporter { bank }
    }

    pub fn make_sbi(_: &ImportOptions) -> Box<dyn Importer> {
        Box::new(FdAdviceImporter::new(Bank::Sbi))
    }

    pub fn make_icici(_: &ImportOptions) -> Box<dyn Importer> {
        Box::new(FdAdviceImporter::new(Bank::Icici))
    }

    pub fn make_hdfc(_: &ImportOptions) -> Box<dyn Importer> {
        Box::new(FdAdviceImporter::new(Bank::Hdfc))
    }

    /// Reads an advice's text, as pdfplumber extracts it (`None` for a file that does not
    /// open, which Python treats as an unknown layout).
    pub fn parse_text(&self, text: Option<&str>) -> ImportResult {
        let source = self.bank.source();
        let mut result = ImportResult::new(source);
        let read = text.map(|t| self.bank.read(t));
        let deposit = match read {
            Some(Ok(Some(d))) if d.maturity_inr <= d.principal_inr => Err(Unread::PaysOutInterest),
            Some(Ok(Some(d))) => Ok(d),
            Some(Err(Unread::PaysOutInterest)) => Err(Unread::PaysOutInterest),
            Some(Ok(None) | Err(Unread::Layout)) | None => Err(Unread::Layout),
        };
        let deposit = match deposit {
            Ok(d) => d,
            Err(Unread::PaysOutInterest) => {
                result.errors.push(
                    "This deposit pays out interest along the way, which is not supported yet."
                        .into(),
                );
                return result;
            }
            Err(Unread::Layout) => {
                result.errors.push(format!(
                    "The layout of this {} FD advice was not recognised.",
                    self.bank.name()
                ));
                return result;
            }
        };
        let days = (deposit.maturity_date - deposit.start_date).get_days();
        let years = f64::from(days) / 365.0;
        let Some(expected) = expected_maturity(&deposit, years) else {
            result.errors.push(format!(
                "Could not check the maturity amount of this {} FD advice.",
                self.bank.name()
            ));
            return result;
        };
        if (expected - deposit.maturity_inr).abs() > MATURITY_TOLERANCE * expected {
            result.warnings.push(format!(
                "The printed maturity amount \u{20b9}{} does not fit the rate and dates, which \
                 give about \u{20b9}{}.",
                thousands_2(deposit.maturity_inr),
                thousands(expected)
            ));
        }
        let Ok(cents) = round_to_int(deposit.principal_inr * 100.0) else {
            result.errors.push(format!(
                "The layout of this {} FD advice was not recognised.",
                self.bank.name()
            ));
            return result;
        };
        let key = format!(
            "{}|{}|{}|{cents}",
            deposit.bank, deposit.account, deposit.start_date
        );
        let tail: String = {
            let chars: Vec<char> = deposit.account.chars().collect();
            chars[chars.len().saturating_sub(4)..].iter().collect()
        };
        let mut txn = ParsedTransaction::new(
            source,
            AssetType::Fd,
            &format!(
                "{} FD {tail} ({})",
                deposit.bank,
                crate::cdsl::day_text(deposit.start_date)
            ),
            &deposit.identifier(),
            TxnType::Contribution,
            deposit.start_date,
        );
        txn.amount_inr = -deposit.principal_inr;
        txn.txn_id = format!("fd_{}", sha256_hex(&key));
        result.transactions.push(txn);
        result.deposit = Some(deposit);
        result
    }
}

impl Importer for FdAdviceImporter {
    fn source(&self) -> Source {
        self.bank.source()
    }

    fn asset_type(&self) -> AssetType {
        AssetType::Fd
    }

    fn format(&self) -> Format {
        Format::Pdf
    }

    fn parse(&self, file: &[u8]) -> ImportResult {
        let text = Pdf::open(file, None).ok().map(|pdf| pdf.texts().join("\n"));
        self.parse_text(text.as_deref())
    }
}
