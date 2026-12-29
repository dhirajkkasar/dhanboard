//! The commands and flags.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

const AFTER: &str = "\
Every command but `demo` asks the Dhanboard server, which must be running.
DHANBOARD_API is its address (default http://localhost:8000); API_TOKEN is sent when set.";

#[derive(Debug, Parser)]
#[command(name = "dhan", version, about = "The Dhanboard command line.", after_help = AFTER)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Import data from a PDF or CSV file
    #[command(subcommand)]
    Import(Import),
    /// Add a holding, a transaction, a valuation or a goal by hand
    #[command(subcommand)]
    Add(Add),
    /// Register a household member by PAN
    AddMember {
        /// PAN card number (e.g. ABCDE1234F)
        #[arg(long)]
        pan: String,
        /// Display name for the member
        #[arg(long)]
        member_name: String,
    },
    /// List resources
    #[command(subcommand)]
    List(List),
    /// Change a holding's share of a goal
    #[command(subcommand)]
    Update(Update),
    /// Take a holding out of a goal
    #[command(subcommand)]
    Remove(Remove),
    /// Delete a goal
    #[command(subcommand)]
    Delete(Delete),
    /// First-time setup: import every kind of investment, one question at a time
    QuickStart,
    /// Fetch prices for every holding now
    RefreshPrices,
    /// Take a net worth snapshot now
    Snapshot,
    /// Back up the database now: to your backup folder, or to Google Drive (signing in the first time)
    Backup {
        /// Google Drive only: the Drive folder for this copy (default: the one the server is set up with)
        #[arg(long)]
        folder: Option<String>,
        /// Sign in to Google again, to keep the copies in another account
        #[arg(long)]
        sign_in_again: bool,
    },
    /// Fetch and apply NSE corporate actions (bonus, split, dividend)
    FetchCorpActions {
        /// One holding; every Indian stock when left out
        #[arg(long)]
        asset_id: Option<i64>,
    },
    /// Statements mailbox: setup, connection test, check
    #[command(subcommand)]
    Inbox(Inbox),
    /// Income tax returns (per PAN, per financial year)
    #[command(subcommand)]
    Itr(Itr),
    /// Make a new database holding the made-up demo household, to try the app on
    Demo {
        /// The new database; must not exist yet
        new_db: PathBuf,
    },
    /// Copy the Python app's database into a new Dhanboard database
    #[command(hide = true)]
    Migrate {
        /// The Python app's SQLite file; only read
        python_db: PathBuf,
        /// The new Dhanboard database; must not exist yet
        new_db: PathBuf,
    },
}

/// Whose holdings a command adds to.
#[derive(Debug, Args)]
pub struct Whose {
    /// PAN of the member (e.g. ABCDE1234F)
    #[arg(long)]
    pub pan: String,
    /// Member display name: only used when creating a new member
    #[arg(long)]
    pub member_name: Option<String>,
}

/// A statement file to import.
#[derive(Debug, Args)]
pub struct FileImport {
    /// Path to the file
    pub file: PathBuf,
    #[command(flatten)]
    pub whose: Whose,
    /// Save without the first question; risks are still asked about
    #[arg(long)]
    pub yes: bool,
}

#[derive(Debug, Subcommand)]
pub enum Import {
    /// Import a PPF statement (CSV)
    Ppf(FileImport),
    /// Import an EPF passbook (PDF)
    Epf(FileImport),
    /// Import a CAS (PDF)
    Cas(FileImport),
    /// Import an NPS statement (CSV or PDF)
    Nps(FileImport),
    /// Import a Zerodha tradebook (CSV)
    Zerodha(FileImport),
    /// Import Fidelity open-lots and closed-lots CSVs (USD export)
    FidelityLots {
        /// Open lots CSV (holdings snapshot)
        #[arg(long)]
        open: PathBuf,
        /// Closed lots CSV (sale history)
        #[arg(long)]
        closed: PathBuf,
        /// Ticker symbol, e.g. AMZN (asked for when left out)
        #[arg(long)]
        ticker: Option<String>,
        /// JSON map of YYYY-MM to the USD/INR rate, e.g. '{"2025-03": 86.5}' (default: SBI's rate)
        #[arg(long)]
        exchange_rates: Option<String>,
        #[command(flatten)]
        whose: Whose,
        /// Save without the first question; risks are still asked about
        #[arg(long)]
        yes: bool,
    },
    /// Import an IBKR Activity Flex Query trades CSV
    Ibkr {
        /// Path to the CSV
        file: PathBuf,
        /// JSON map of YYYY-MM to the USD/INR rate, e.g. '{"2026-05": 86.0}' (default: SBI's rate)
        #[arg(long)]
        exchange_rates: Option<String>,
        #[command(flatten)]
        whose: Whose,
        /// Save without the first question; risks are still asked about
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
#[value(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Compounding {
    Monthly,
    Quarterly,
    HalfYearly,
    Yearly,
}

impl Compounding {
    pub fn as_str(self) -> &'static str {
        match self {
            Compounding::Monthly => "MONTHLY",
            Compounding::Quarterly => "QUARTERLY",
            Compounding::HalfYearly => "HALF_YEARLY",
            Compounding::Yearly => "YEARLY",
        }
    }
}

/// The terms of a deposit.
#[derive(Debug, Args)]
pub struct Deposit {
    #[arg(long)]
    pub name: String,
    #[arg(long)]
    pub bank: String,
    /// Annual interest rate %
    #[arg(long, allow_negative_numbers = true)]
    pub rate: f64,
    /// Start date YYYY-MM-DD
    #[arg(long)]
    pub start: String,
    /// Maturity date YYYY-MM-DD
    #[arg(long)]
    pub maturity: String,
    #[arg(long, value_enum, default_value = "QUARTERLY")]
    pub compounding: Compounding,
}

/// A purchase of a holding that is bought by the unit.
#[derive(Debug, Args)]
pub struct Purchase {
    #[arg(long)]
    pub name: String,
    /// Purchase date YYYY-MM-DD
    #[arg(long)]
    pub date: String,
    /// Units bought
    #[arg(long, allow_negative_numbers = true)]
    pub units: f64,
    /// Price per unit in INR
    #[arg(long, allow_negative_numbers = true)]
    pub price: f64,
}

/// A purchase or vest of US shares.
#[derive(Debug, Args)]
pub struct UsPurchase {
    #[arg(long)]
    pub name: String,
    /// Ticker symbol
    #[arg(long)]
    pub identifier: Option<String>,
    /// Date YYYY-MM-DD
    #[arg(long)]
    pub date: String,
    #[arg(long, allow_negative_numbers = true)]
    pub units: f64,
    /// Price per share in USD
    #[arg(long, allow_negative_numbers = true)]
    pub price: f64,
    /// USD/INR rate on the day
    #[arg(long, allow_negative_numbers = true)]
    pub forex: f64,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
#[value(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TxnKind {
    Buy,
    Sell,
    Sip,
    Redemption,
    Dividend,
    Interest,
    Contribution,
    Withdrawal,
    Vest,
    Transfer,
    Bonus,
    Split,
}

impl TxnKind {
    pub fn as_str(self) -> &'static str {
        match self {
            TxnKind::Buy => "BUY",
            TxnKind::Sell => "SELL",
            TxnKind::Sip => "SIP",
            TxnKind::Redemption => "REDEMPTION",
            TxnKind::Dividend => "DIVIDEND",
            TxnKind::Interest => "INTEREST",
            TxnKind::Contribution => "CONTRIBUTION",
            TxnKind::Withdrawal => "WITHDRAWAL",
            TxnKind::Vest => "VEST",
            TxnKind::Transfer => "TRANSFER",
            TxnKind::Bonus => "BONUS",
            TxnKind::Split => "SPLIT",
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum Add {
    /// Add a fixed deposit
    Fd {
        #[command(flatten)]
        terms: Deposit,
        #[command(flatten)]
        whose: Whose,
        /// Principal amount in INR
        #[arg(long, allow_negative_numbers = true)]
        principal: f64,
        /// Mark it matured (worked out from the maturity date when left out)
        #[arg(long)]
        matured: bool,
    },
    /// Add a recurring deposit
    Rd {
        #[command(flatten)]
        terms: Deposit,
        #[command(flatten)]
        whose: Whose,
        /// Monthly instalment in INR
        #[arg(long, allow_negative_numbers = true)]
        installment: f64,
    },
    /// Add a real estate property
    RealEstate {
        #[arg(long)]
        name: String,
        /// Purchase price in INR
        #[arg(long, allow_negative_numbers = true)]
        purchase_amount: f64,
        /// Purchase date YYYY-MM-DD
        #[arg(long)]
        purchase_date: String,
        /// Current market value in INR
        #[arg(long, allow_negative_numbers = true)]
        current_value: f64,
        /// Date of the current value YYYY-MM-DD
        #[arg(long)]
        value_date: String,
        #[command(flatten)]
        whose: Whose,
    },
    /// Add a gold purchase (grams, price per gram)
    Gold {
        #[command(flatten)]
        purchase: Purchase,
        #[command(flatten)]
        whose: Whose,
    },
    /// Add a Sovereign Gold Bond purchase; name it by its NSE symbol (SGBDE31III) to get its price
    Sgb {
        #[command(flatten)]
        purchase: Purchase,
        #[command(flatten)]
        whose: Whose,
    },
    /// Add an RSU vest
    Rsu {
        #[command(flatten)]
        vest: UsPurchase,
        #[command(flatten)]
        whose: Whose,
        /// e.g. 'Perquisite tax: ₹1,23,000'
        #[arg(long)]
        notes: Option<String>,
    },
    /// Add a US stock purchase
    UsStock {
        #[command(flatten)]
        purchase: UsPurchase,
        #[command(flatten)]
        whose: Whose,
    },
    /// Add a month's EPF contribution (after the first passbook import)
    EpfContribution(EpfMonth),
    /// Create a goal and, optionally, give it shares of holdings
    Goal {
        #[arg(long)]
        name: String,
        /// Target corpus in INR
        #[arg(long, allow_negative_numbers = true)]
        target: f64,
        /// Target date YYYY-MM-DD
        #[arg(long)]
        date: String,
        /// A holding's share, 'Name:pct'; repeatable (e.g. 'HDFC MF:100'). A holding's shares
        /// over all goals add up to 100
        #[arg(long = "asset", value_name = "NAME:PCT")]
        assets: Vec<String>,
        #[arg(long)]
        notes: Option<String>,
        /// Expected annual return %
        #[arg(long, allow_negative_numbers = true, default_value_t = 12.0)]
        assumed_return: f64,
    },
    /// Add a valuation to a holding
    Valuation {
        /// Holding name (closest match)
        #[arg(long)]
        asset: String,
        /// Value in INR
        #[arg(long, allow_negative_numbers = true)]
        value: f64,
        /// Valuation date YYYY-MM-DD
        #[arg(long)]
        date: String,
    },
    /// Add a transaction to a holding
    Txn(TxnArgs),
}

/// One month of EPF.
#[derive(Debug, Args)]
pub struct EpfMonth {
    /// EPF holding name (closest match)
    #[arg(long)]
    pub asset: String,
    /// Contribution month, MM/YYYY (e.g. 03/2026)
    #[arg(long, value_name = "MM/YYYY")]
    pub month_year: String,
    /// Employee EPF contribution in INR
    #[arg(long, allow_negative_numbers = true)]
    pub employee_share: f64,
    /// EPS (pension) contribution in INR
    #[arg(long, allow_negative_numbers = true, default_value_t = 1250.0)]
    pub eps_share: f64,
    /// Employer EPF contribution in INR (default: employee share minus EPS share)
    #[arg(long, allow_negative_numbers = true)]
    pub employer_share: Option<f64>,
    #[arg(long, allow_negative_numbers = true)]
    pub employee_interest: Option<f64>,
    #[arg(long, allow_negative_numbers = true)]
    pub employer_interest: Option<f64>,
    #[arg(long, allow_negative_numbers = true)]
    pub eps_interest: Option<f64>,
}

/// A transaction typed in.
#[derive(Debug, Args)]
pub struct TxnArgs {
    /// Holding name (closest match)
    #[arg(long)]
    pub asset: String,
    #[arg(long = "type", value_enum)]
    pub txn_type: TxnKind,
    /// Date YYYY-MM-DD
    #[arg(long)]
    pub date: String,
    /// Amount in INR (negative = money put in, positive = money taken out)
    #[arg(long, allow_negative_numbers = true)]
    pub amount: f64,
    #[arg(long, allow_negative_numbers = true)]
    pub units: Option<f64>,
    /// Price per unit
    #[arg(long, allow_negative_numbers = true)]
    pub price: Option<f64>,
    /// Exchange rate (for USD holdings)
    #[arg(long, allow_negative_numbers = true)]
    pub forex: Option<f64>,
    #[arg(long)]
    pub notes: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum List {
    /// List every holding
    Assets,
}

/// A holding's share of a goal.
#[derive(Debug, Args)]
pub struct Share {
    /// Goal name (closest match)
    #[arg(long)]
    pub goal: String,
    /// Holding name (closest match)
    #[arg(long)]
    pub asset: String,
}

#[derive(Debug, Subcommand)]
pub enum Update {
    /// Change a holding's share of a goal
    GoalAllocation {
        #[command(flatten)]
        share: Share,
        /// New share %, a multiple of 10
        #[arg(long)]
        pct: i64,
    },
}

#[derive(Debug, Subcommand)]
pub enum Remove {
    /// Take a holding out of a goal
    GoalAllocation(Share),
}

#[derive(Debug, Subcommand)]
pub enum Delete {
    /// Delete a goal and its shares
    Goal {
        /// Goal name (closest match)
        #[arg(long)]
        name: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum Inbox {
    /// Enter the mailbox and statement passwords (kept in the system's secret store)
    Setup,
    /// Check that the mailbox can be read
    Test,
    /// Open waiting statements and say what and whose they are; saves nothing
    Identify,
    /// Import waiting statements; anything doubtful waits for you
    Check {
        /// Say what would happen and save nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// List files waiting for a decision, and why
    Waiting,
    /// Save a waiting file in spite of its reasons
    Approve {
        file_id: i64,
        /// Whose file it is, when the app could not tell
        #[arg(long)]
        pan: Option<String>,
    },
    /// Finish with a waiting file without saving it
    Dismiss { file_id: i64 },
}

/// A member's return for a financial year.
#[derive(Debug, Args)]
pub struct Year {
    /// Member PAN
    #[arg(long)]
    pub pan: String,
    /// Financial year (e.g. 2025-26)
    #[arg(long)]
    pub fy: String,
}

#[derive(Debug, Subcommand)]
pub enum Itr {
    /// Create (or fetch) a PAN's return for a financial year
    Prepare {
        #[command(flatten)]
        year: Year,
        /// Name to use if the member does not exist yet
        #[arg(long)]
        member_name: Option<String>,
    },
    /// List a member's returns
    List {
        #[arg(long)]
        pan: String,
    },
    /// Read a Form 16 PDF into the return
    Form16 {
        #[command(flatten)]
        year: Year,
        /// Path to the Form 16 PDF
        #[arg(long)]
        file: PathBuf,
    },
    /// Read Form 26AS or the AIS into the return
    TaxStatement {
        #[command(flatten)]
        year: Year,
        /// Path to the Form 26AS or AIS file
        #[arg(long)]
        file: PathBuf,
    },
    /// Import a filed return's JSON: its details and losses carry into the next year
    ImportFiled {
        #[arg(long)]
        pan: String,
        /// Path to the filed ITR JSON
        #[arg(long)]
        file: PathBuf,
    },
    /// Fill the return from the department's pre-filled JSON
    Prefill {
        #[command(flatten)]
        year: Year,
        /// Path to the pre-filled JSON
        #[arg(long)]
        file: PathBuf,
    },
    /// Start a revised return as a copy of the filed one
    Revise(Year),
    /// List what is still missing from a return
    Check(Year),
    /// Work the return out from the holdings and what was entered
    Assemble(Year),
    /// Make and check the return file; optionally write it out
    Generate {
        #[command(flatten)]
        year: Year,
        /// Make the file although figures differ from the department's
        #[arg(long)]
        confirm: bool,
        /// Write the file here (import it into the Common Offline Utility; do NOT upload it to the portal)
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Write the return file already made
    Download {
        #[command(flatten)]
        year: Year,
        /// Destination file
        #[arg(long)]
        out: PathBuf,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn the_flags_hold_together() {
        Cli::command().debug_assert();
    }

    #[test]
    fn the_python_command_lines_still_parse() {
        let parse = |line: &str| Cli::try_parse_from(line.split(' '));
        assert!(parse("dhan import ppf ppf.csv --pan ABCDE1234F --member-name Asha --yes").is_ok());
        assert!(parse("dhan add fd --name FD --pan ABCDE1234F --bank HDFC --principal 500000 --rate 7.1 --start 2024-01-15 --maturity 2025-01-15 --compounding QUARTERLY").is_ok());
        assert!(
            parse("dhan add txn --asset X --type VEST --date 2024-09-01 --amount -90000 --units 5")
                .is_ok()
        );
        assert!(
            parse(
                "dhan add goal --name G --target 100 --date 2040-01-01 --asset A:50 --asset B:50"
            )
            .is_ok()
        );
        assert!(
            parse(
                "dhan add epf-contribution --asset EPF --month-year 03/2026 --employee-share 5000"
            )
            .is_ok()
        );
        assert!(parse("dhan update goal-allocation --goal G --asset A --pct 30").is_ok());
        assert!(
            parse("dhan itr generate --pan ABCDE1234F --fy 2025-26 --confirm --out r.json").is_ok()
        );
        assert!(parse("dhan inbox approve 7 --pan ABCDE1234F").is_ok());
        assert!(parse("dhan fetch-corp-actions --asset-id 3").is_ok());
        assert!(parse("dhan add fd --name FD --pan ABCDE1234F --bank HDFC --principal 1 --rate 7 --start 2024-01-15 --maturity 2025-01-15 --compounding DAILY").is_err());
    }
}
