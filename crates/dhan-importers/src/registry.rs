//! Finds the importer for a source and format (`ImporterRegistry`).

use std::fmt;

use crate::importer::{ImportOptions, Importer};
use crate::result::{Format, Source};

/// Makes a fresh importer for one file.
pub type Make = fn(&ImportOptions) -> Box<dyn Importer>;

/// One registered importer.
#[derive(Clone, Copy)]
pub struct Entry {
    pub source: Source,
    pub format: Format,
    pub make: Make,
}

impl fmt::Debug for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Entry({}, {})", self.source, self.format)
    }
}

/// No importer reads this source and format.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("No importer for source={wanted} format={format}. Registered: {registered}")]
pub struct NoImporter {
    /// Python's `repr` of the source asked for, as the message shows it.
    wanted: String,
    format: String,
    registered: String,
}

/// The importers the app knows, by (source, format).
#[derive(Clone, Debug, Default)]
pub struct Registry {
    entries: Vec<Entry>,
}

impl Registry {
    /// Every importer of the app.
    pub fn standard() -> Registry {
        use crate::{
            CasImporter, CdslImporter, ContractNoteImporter, EpfImporter, FdAdviceImporter,
            FidelityClosedImporter, FidelityOpenImporter, IbkrImporter, MfCentralImporter,
            NpsImporter, NpsPdfImporter, PaasaOrderImporter, PaasaSnapshotImporter, PpfImporter,
            ZerodhaImporter,
        };
        let entry = |source, format, make| Entry {
            source,
            format,
            make,
        };
        Registry::with(vec![
            entry(Source::Cas, Format::Pdf, CasImporter::make),
            entry(Source::Cdsl, Format::Pdf, CdslImporter::make),
            entry(Source::MfCentral, Format::Pdf, MfCentralImporter::make),
            entry(Source::Zerodha, Format::Csv, ZerodhaImporter::make),
            entry(
                Source::Zerodha,
                Format::Pdf,
                ContractNoteImporter::make_zerodha,
            ),
            entry(Source::Nps, Format::Pdf, NpsPdfImporter::make),
            entry(Source::SbiFd, Format::Pdf, FdAdviceImporter::make_sbi),
            entry(Source::IciciFd, Format::Pdf, FdAdviceImporter::make_icici),
            entry(Source::HdfcFd, Format::Pdf, FdAdviceImporter::make_hdfc),
            entry(Source::Epf, Format::Pdf, EpfImporter::make),
            entry(Source::PaasaOrder, Format::Txt, PaasaOrderImporter::make),
            entry(Source::Paasa, Format::Pdf, PaasaSnapshotImporter::make),
            entry(Source::Ppf, Format::Csv, PpfImporter::make),
            entry(Source::Nps, Format::Csv, NpsImporter::make),
            entry(
                Source::FidelityOpen,
                Format::Csv,
                FidelityOpenImporter::make,
            ),
            entry(
                Source::FidelityClosed,
                Format::Csv,
                FidelityClosedImporter::make,
            ),
            entry(Source::Ibkr, Format::Csv, IbkrImporter::make),
        ])
    }

    /// The given importers only; a later entry for the same key replaces an earlier one.
    pub fn with(entries: Vec<Entry>) -> Registry {
        let mut registry = Registry::default();
        for entry in entries {
            registry.add(entry);
        }
        registry
    }

    /// Registers an importer, replacing any for the same source and format.
    pub fn add(&mut self, entry: Entry) {
        self.entries
            .retain(|e| (e.source, e.format) != (entry.source, entry.format));
        self.entries.push(entry);
    }

    /// A fresh importer for the source and format, as the API names them.
    ///
    /// # Errors
    /// [`NoImporter`] when none is registered for them.
    pub fn get(
        &self,
        source: &str,
        format: &str,
        options: &ImportOptions,
    ) -> Result<Box<dyn Importer>, NoImporter> {
        self.entries
            .iter()
            .find(|e| e.source.as_str() == source && e.format.as_str() == format)
            .map(|e| (e.make)(options))
            .ok_or_else(|| NoImporter {
                wanted: dhan_pytext::py_repr(&clip(source)),
                format: dhan_pytext::py_repr(&clip(format)),
                registered: python_list(&self.list_registered()),
            })
    }

    /// Every registered (source, format), sorted.
    pub fn list_registered(&self) -> Vec<(&'static str, &'static str)> {
        let mut keys: Vec<_> = self
            .entries
            .iter()
            .map(|e| (e.source.as_str(), e.format.as_str()))
            .collect();
        keys.sort_unstable();
        keys
    }
}

/// `[('cas', 'pdf'), ('nps', 'csv')]`, as Python prints a list of pairs.
fn python_list(keys: &[(&str, &str)]) -> String {
    let items: Vec<String> = keys
        .iter()
        .map(|(s, f)| format!("('{s}', '{f}')"))
        .collect();
    format!("[{}]", items.join(", "))
}

/// The first 100 characters of a name asked for, for the message. Python showed it whole.
fn clip(name: &str) -> String {
    name.chars().take(100).collect()
}
