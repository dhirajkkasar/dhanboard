//! Reading a file in another process. Loading a PDF takes many times its size in memory,
//! and a crafted one can take long to read, so the server reads each file in a worker
//! process whose memory and time are capped: a file that is too much stops only the worker.
//!
//! The app sets how a worker runs with [`read_apart`]; the worker answers with [`serve`].
//! Without it (tests, tools), files are read in this process.

use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};

use crate::text::{Local, MAX_PAGES, MAX_PDF_BYTES, Page, PdfError};

/// Runs one request in a worker and gives back its answer, or why there is none.
pub trait Isolation: Send + Sync {
    /// # Errors
    /// When the worker failed, was stopped or took too long.
    fn run(&self, request: Vec<u8>) -> Result<Vec<u8>, String>;
}

static ISOLATION: OnceLock<Box<dyn Isolation>> = OnceLock::new();

/// From now on, every file is read by `isolation`. Only the first call counts; it says
/// whether this one did.
pub fn read_apart(isolation: Box<dyn Isolation>) -> bool {
    ISOLATION.set(isolation).is_ok()
}

fn isolation() -> Option<&'static dyn Isolation> {
    ISOLATION.get().map(AsRef::as_ref)
}

/// The version of the questions and answers: a worker of another build refuses them.
const VERSION: u32 = 1;

/// What a worker is asked, on the request's first line; the file follows it.
#[derive(Debug, Serialize, Deserialize)]
struct Request {
    version: u32,
    ask: Ask,
}

/// Which pages' reading comes with an opened file, so one worker run does both.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
enum Want {
    Texts,
    Pages,
}

#[derive(Debug, Serialize, Deserialize)]
enum Ask {
    Open {
        password: Option<String>,
        want: Want,
    },
    OpenAny {
        passwords: Vec<String>,
    },
    Texts {
        password: Option<String>,
    },
    Pages {
        password: Option<String>,
    },
    Unlocked {
        password: Option<String>,
    },
}

/// What a worker answers on its first line. An unlocked file's bytes follow it.
#[derive(Debug, Serialize, Deserialize)]
enum Answer {
    Opened {
        pages: usize,
        created: String,
        which: Option<usize>,
        texts: Option<Vec<String>>,
        read: Option<Vec<Page>>,
    },
    Texts(Vec<String>),
    Pages(Vec<Page>),
    Unlocked,
    Failed(PdfError),
}

fn request(ask: Ask, file: &[u8]) -> Vec<u8> {
    let mut out = serde_json::to_vec(&Request {
        version: VERSION,
        ask,
    })
    .unwrap_or_default();
    out.push(b'\n');
    out.extend_from_slice(file);
    out
}

/// The first line and what follows it.
fn split(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let end = bytes.iter().position(|b| *b == b'\n')?;
    Some((&bytes[..end], &bytes[end + 1..]))
}

/// The worker's side: answers one request. Never panics; a file that cannot be read, or a
/// request of another version, is answered as a file that cannot be read.
#[must_use]
pub fn serve(input: &[u8]) -> Vec<u8> {
    let asked = split(input).and_then(|(head, file)| {
        let r = serde_json::from_slice::<Request>(head).ok()?;
        (r.version == VERSION).then_some((r.ask, file))
    });
    let (answer, rest) = match asked {
        Some((ask, file)) => answer(ask, file),
        None => (Answer::Failed(PdfError::NotPdf), Vec::new()),
    };
    let mut out = serde_json::to_vec(&answer).unwrap_or_default();
    out.push(b'\n');
    out.extend(rest);
    out
}

fn answer(ask: Ask, file: &[u8]) -> (Answer, Vec<u8>) {
    let open = |password: Option<String>| Local::open(file, password.as_deref());
    let done = match ask {
        Ask::Open { password, want } => open(password).map(|pdf| opened(&pdf, None, want)),
        Ask::OpenAny { passwords } => {
            let passwords: Vec<&str> = passwords.iter().map(String::as_str).collect();
            Local::open_with_any(file, &passwords)
                .map(|(pdf, which)| opened(&pdf, which, Want::Texts))
        }
        Ask::Texts { password } => open(password).map(|pdf| Answer::Texts(pdf.texts())),
        Ask::Pages { password } => open(password).map(|pdf| Answer::Pages(pdf.pages())),
        Ask::Unlocked { password } => {
            return match open(password).and_then(Local::unlocked) {
                Ok(bytes) => (Answer::Unlocked, bytes),
                Err(e) => (Answer::Failed(e), Vec::new()),
            };
        }
    };
    (done.unwrap_or_else(Answer::Failed), Vec::new())
}

fn opened(pdf: &Local, which: Option<usize>, want: Want) -> Answer {
    Answer::Opened {
        pages: pdf.page_count(),
        created: pdf.creation_date(),
        which,
        texts: matches!(want, Want::Texts).then(|| pdf.texts()),
        read: matches!(want, Want::Pages).then(|| pdf.pages()),
    }
}

/// Asks the worker; a worker that failed answers as a file that cannot be read (the
/// [`Isolation`] says why where it logs).
fn ask(isolation: &dyn Isolation, ask: Ask, file: &[u8]) -> (Answer, Vec<u8>) {
    let parsed = isolation.run(request(ask, file)).ok().and_then(|out| {
        let (head, rest) = split(&out)?;
        Some((serde_json::from_slice::<Answer>(head).ok()?, rest.to_vec()))
    });
    parsed.unwrap_or((Answer::Failed(PdfError::NotPdf), Vec::new()))
}

/// An open PDF.
pub struct Pdf(Inner);

enum Inner {
    Here(Box<Local>),
    /// Read by a worker: what it read with the file is kept, anything else is asked of a
    /// worker of its own.
    Apart(Box<Apart>),
}

struct Apart {
    isolation: &'static dyn Isolation,
    file: Arc<[u8]>,
    password: Option<String>,
    pages: usize,
    created: String,
    texts: Option<Vec<String>>,
    read: Option<Vec<Page>>,
}

impl Apart {
    /// Opens `file` in a worker, which reads what is wanted with it.
    fn open(
        isolation: &'static dyn Isolation,
        file: &[u8],
        asked: Ask,
        password_of: impl Fn(Option<usize>) -> Option<String>,
    ) -> Result<(Apart, Option<usize>), PdfError> {
        // Refused here, as in this process, before the file is copied and sent.
        if file.len() > MAX_PDF_BYTES {
            return Err(PdfError::NotPdf);
        }
        match ask(isolation, asked, file).0 {
            Answer::Opened {
                pages,
                created,
                which,
                texts,
                read,
            } => {
                let pages = pages.min(MAX_PAGES);
                let password = password_of(which);
                let fit = |n: usize| n == pages;
                Ok((
                    Apart {
                        isolation,
                        file: file.into(),
                        password,
                        pages,
                        created,
                        texts: texts.filter(|t| fit(t.len())),
                        read: read.filter(|r| fit(r.len())),
                    },
                    which,
                ))
            }
            Answer::Failed(e) => Err(e),
            _ => Err(PdfError::NotPdf),
        }
    }

    /// Asks a worker for more; `None` when it failed.
    fn more(&self, asked: Ask) -> Option<Answer> {
        match ask(self.isolation, asked, &self.file).0 {
            Answer::Failed(_) => None,
            answer => Some(answer),
        }
    }
}

impl std::fmt::Debug for Pdf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pdf")
            .field("pages", &self.page_count())
            .finish_non_exhaustive()
    }
}

impl Pdf {
    /// Opens a file, with its password when it is locked (pdfplumber passes `""` when none),
    /// to read its text.
    ///
    /// # Errors
    /// Why the file could not be opened; a file too much for the worker is
    /// [`PdfError::NotPdf`].
    pub fn open(bytes: &[u8], password: Option<&str>) -> Result<Pdf, PdfError> {
        Pdf::open_for(bytes, password, Want::Texts)
    }

    /// Opens a file to read its pages' text and tables: in a worker, one run does both.
    ///
    /// # Errors
    /// As [`Pdf::open`].
    pub fn open_for_tables(bytes: &[u8], password: Option<&str>) -> Result<Pdf, PdfError> {
        Pdf::open_for(bytes, password, Want::Pages)
    }

    fn open_for(bytes: &[u8], password: Option<&str>, want: Want) -> Result<Pdf, PdfError> {
        let Some(isolation) = isolation() else {
            return Local::open(bytes, password).map(|pdf| Pdf(Inner::Here(Box::new(pdf))));
        };
        let password = password.map(str::to_owned);
        let asked = Ask::Open {
            password: password.clone(),
            want,
        };
        Apart::open(isolation, bytes, asked, move |_| password.clone())
            .map(|(apart, _)| Pdf(Inner::Apart(Box::new(apart))))
    }

    /// Opens a file with no password, or else with the first of `passwords` that opens it,
    /// whose position is given.
    ///
    /// # Errors
    /// [`PdfError::WrongPassword`] when none opens it, and why else it could not be read.
    pub fn open_with_any(
        bytes: &[u8],
        passwords: &[&str],
    ) -> Result<(Pdf, Option<usize>), PdfError> {
        let Some(isolation) = isolation() else {
            return Local::open_with_any(bytes, passwords)
                .map(|(pdf, which)| (Pdf(Inner::Here(Box::new(pdf))), which));
        };
        let asked = Ask::OpenAny {
            passwords: passwords.iter().map(|p| (*p).to_owned()).collect(),
        };
        // Opened with none when `which` is `None`.
        let password_of = |which: Option<usize>| {
            which
                .and_then(|i| passwords.get(i))
                .map(|p| (*p).to_owned())
        };
        let (apart, which) = Apart::open(isolation, bytes, asked, password_of)?;
        Ok((Pdf(Inner::Apart(Box::new(apart))), which))
    }

    /// The file without its password, as pdfium saves it with `FPDF_REMOVE_SECURITY`.
    ///
    /// # Errors
    /// When the document cannot be written out again, or the worker could not do it.
    pub fn unlocked(self) -> Result<Vec<u8>, PdfError> {
        match self.0 {
            Inner::Here(pdf) => (*pdf).unlocked(),
            Inner::Apart(a) => {
                let asked = Ask::Unlocked {
                    password: a.password.clone(),
                };
                match ask(a.isolation, asked, &a.file) {
                    (Answer::Unlocked, bytes) => Ok(bytes),
                    (Answer::Failed(e), _) => Err(e),
                    _ => Err(PdfError::NotPdf),
                }
            }
        }
    }

    pub fn page_count(&self) -> usize {
        match &self.0 {
            Inner::Here(pdf) => pdf.page_count(),
            Inner::Apart(a) => a.pages,
        }
    }

    /// The `CreationDate` of the file's information dictionary, as pdfplumber decodes it,
    /// or `""` when there is none.
    pub fn creation_date(&self) -> String {
        match &self.0 {
            Inner::Here(pdf) => pdf.creation_date(),
            Inner::Apart(a) => a.created.clone(),
        }
    }

    /// Every page's text, as `[page.extract_text() for page in pdf.pages]`. Work on one
    /// document is bounded; pages past the bound, or that a worker could not finish, come
    /// back empty.
    pub fn texts(&self) -> Vec<String> {
        match &self.0 {
            Inner::Here(pdf) => pdf.texts(),
            Inner::Apart(a) => {
                if let Some(texts) = &a.texts {
                    return texts.clone();
                }
                let asked = Ask::Texts {
                    password: a.password.clone(),
                };
                match a.more(asked) {
                    Some(Answer::Texts(t)) if t.len() == a.pages => t,
                    _ => vec![String::new(); a.pages],
                }
            }
        }
    }

    /// The first page's text alone, as `pdf.pages[0].extract_text()`; `""` for none.
    pub fn first_text(&self) -> String {
        match &self.0 {
            Inner::Here(pdf) => pdf.first_text(),
            // The first page is read first, so its text is the same read alone or with the
            // others.
            Inner::Apart(_) => self.texts().into_iter().next().unwrap_or_default(),
        }
    }

    /// Every page's text and tables, as `page.extract_text()` and `page.extract_tables()`.
    pub fn pages(&self) -> Vec<Page> {
        match &self.0 {
            Inner::Here(pdf) => pdf.pages(),
            Inner::Apart(a) => {
                if let Some(read) = &a.read {
                    return read.clone();
                }
                let asked = Ask::Pages {
                    password: a.password.clone(),
                };
                match a.more(asked) {
                    Some(Answer::Pages(p)) if p.len() == a.pages => p,
                    _ => vec![Page::default(); a.pages],
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // a test

    use super::*;

    /// A worker in this process, as the server's would answer.
    struct InProcess;

    impl Isolation for InProcess {
        fn run(&self, request: Vec<u8>) -> Result<Vec<u8>, String> {
            Ok(serve(&request))
        }
    }

    /// A worker that always fails, as one stopped for its memory or time.
    struct Stopped;

    impl Isolation for Stopped {
        fn run(&self, _: Vec<u8>) -> Result<Vec<u8>, String> {
            Err("stopped".into())
        }
    }

    fn apart(isolation: &'static dyn Isolation, bytes: &[u8], want: Want) -> Pdf {
        let asked = Ask::Open {
            password: None,
            want,
        };
        let (a, _) = Apart::open(isolation, bytes, asked, |_| None).unwrap();
        Pdf(Inner::Apart(Box::new(a)))
    }

    fn fixtures() -> Vec<std::path::PathBuf> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tools/parity/reference/pdf_cases");
        let mut all: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "pdf"))
            .collect();
        all.sort();
        all.truncate(12);
        all
    }

    #[test]
    fn a_worker_reads_as_this_process_does() {
        for path in fixtures() {
            let bytes = std::fs::read(&path).unwrap();
            let Ok(here) = Local::open(&bytes, None) else {
                let asked = Ask::Open {
                    password: None,
                    want: Want::Texts,
                };
                assert!(Apart::open(&InProcess, &bytes, asked, |_| None).is_err());
                continue;
            };
            for want in [Want::Texts, Want::Pages] {
                let there = apart(&InProcess, &bytes, want);
                assert_eq!(there.page_count(), here.page_count(), "{}", path.display());
                assert_eq!(there.creation_date(), here.creation_date());
                assert_eq!(there.texts(), here.texts());
                assert_eq!(there.first_text(), here.first_text());
                assert_eq!(there.pages(), here.pages());
            }
        }
    }

    #[test]
    fn a_locked_file_opens_with_its_password_in_a_worker() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tools/parity/reference/locked");
        let json = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.extension().is_some_and(|e| e == "json"))
            .unwrap();
        let want: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&json).unwrap()).unwrap();
        let password = want["password"].as_str().unwrap();
        let bytes = std::fs::read(json.with_extension("pdf")).unwrap();
        let passwords = ["wrong".to_owned(), password.to_owned()];
        let asked = Ask::OpenAny {
            passwords: passwords.to_vec(),
        };
        let (a, which) = Apart::open(&InProcess, &bytes, asked, |w| {
            w.map(|i| passwords[i].clone())
        })
        .unwrap();
        assert_eq!(which, Some(1));
        assert_eq!(a.password.as_deref(), Some(password));
        let there = Pdf(Inner::Apart(Box::new(a)));
        let here = Local::open(&bytes, Some(password)).unwrap();
        assert_eq!(there.texts(), here.texts());
        assert_eq!(there.pages(), here.pages());
        assert_eq!(there.unlocked().unwrap(), here.unlocked().unwrap());
        let wrong = Ask::OpenAny {
            passwords: vec!["wrong".into()],
        };
        assert_eq!(
            Apart::open(&InProcess, &bytes, wrong, |_| None).err(),
            Some(PdfError::WrongPassword)
        );
    }

    #[test]
    fn a_stopped_worker_is_a_file_that_cannot_be_read() {
        let bytes = std::fs::read(&fixtures()[0]).unwrap();
        let asked = Ask::Open {
            password: None,
            want: Want::Texts,
        };
        assert_eq!(
            Apart::open(&Stopped, &bytes, asked, |_| None).err(),
            Some(PdfError::NotPdf)
        );
        // Opened for its text, then the worker for its tables fails: empty pages.
        let Inner::Apart(mut a) = apart(&InProcess, &bytes, Want::Texts).0 else {
            unreachable!()
        };
        a.isolation = &Stopped;
        let pages = a.pages;
        let cut = Pdf(Inner::Apart(a));
        assert!(!cut.texts().is_empty() || pages == 0);
        assert_eq!(cut.pages(), vec![Page::default(); pages]);
    }

    /// A worker that must not be asked.
    struct Never;

    impl Isolation for Never {
        fn run(&self, _: Vec<u8>) -> Result<Vec<u8>, String> {
            panic!("sent to a worker")
        }
    }

    #[test]
    fn a_file_too_large_is_not_sent() {
        let big = vec![b' '; MAX_PDF_BYTES + 1];
        let asked = Ask::Open {
            password: None,
            want: Want::Texts,
        };
        assert_eq!(
            Apart::open(&Never, &big, asked, |_| None).err(),
            Some(PdfError::NotPdf)
        );
    }

    #[test]
    fn a_request_that_is_not_one_is_answered() {
        let other_version = br#"{"version":99,"ask":{"Texts":{"password":null}}}
%PDF"#;
        for input in [&b""[..], b"no line", b"{\"Nope\":1}\n%PDF", other_version] {
            let out = serve(input);
            let (head, _) = split(&out).unwrap();
            assert!(matches!(
                serde_json::from_slice::<Answer>(head).unwrap(),
                Answer::Failed(PdfError::NotPdf)
            ));
        }
    }
}
