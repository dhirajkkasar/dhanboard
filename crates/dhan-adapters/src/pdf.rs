//! PDFs read in worker processes: the program runs itself with [`WORKER`] as its first
//! argument, the worker caps its own memory and processor time, and the caller stops it
//! when it takes too long. At most [`AT_ONCE`] workers run at a time.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use dhan_pdf::{Isolation, MAX_PDF_BYTES};

/// The first argument that makes the program a worker.
pub const WORKER: &str = "pdf-worker";

/// The most memory a worker may take: its heap, through the allocator the program gives
/// [`work`]. Its address space, where the system enforces that (Linux), may be twice it.
const MEMORY: u64 = 1 << 30;
/// The most processor time a worker may take.
#[cfg(unix)]
const CPU_SECONDS: u64 = 60;
/// How long the caller waits for a worker.
const WAIT: Duration = Duration::from_secs(60);
/// How long a request waits for a worker's place before it gives up.
const QUEUE: Duration = Duration::from_secs(120);
/// Workers running at once; more requests wait their turn.
const AT_ONCE: usize = 2;
/// The most a worker may answer: a file's text and tables, or the file unlocked.
const MOST_OUT: u64 = 128 << 20;
/// The most a worker reads: a file and the line before it.
const MOST_IN: u64 = MAX_PDF_BYTES as u64 + (1 << 20);

/// Runs each request in a new worker of `program`.
#[derive(Debug)]
pub struct PdfWorkers {
    program: PathBuf,
    wait: Duration,
    running: Mutex<usize>,
    freed: Condvar,
}

impl PdfWorkers {
    /// Workers of the program running now.
    ///
    /// # Errors
    /// When the program's own path cannot be read.
    pub fn of_this_program() -> std::io::Result<PdfWorkers> {
        Ok(PdfWorkers::new(std::env::current_exe()?))
    }

    #[must_use]
    pub fn new(program: PathBuf) -> PdfWorkers {
        PdfWorkers {
            program,
            wait: WAIT,
            running: Mutex::new(0),
            freed: Condvar::new(),
        }
    }

    /// Waits `wait` for each worker in place of a minute.
    #[must_use]
    pub fn waiting(mut self, wait: Duration) -> PdfWorkers {
        self.wait = wait;
        self
    }

    /// A worker's place, or `None` when none came free in time.
    fn turn(&self) -> Option<Turn<'_>> {
        let deadline = Instant::now() + QUEUE;
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        while *running >= AT_ONCE {
            let left = deadline.checked_duration_since(Instant::now())?;
            running = self
                .freed
                .wait_timeout(running, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        *running += 1;
        Some(Turn(self))
    }

    fn read(&self, request: Vec<u8>) -> Result<Vec<u8>, String> {
        let _turn = self
            .turn()
            .ok_or("every PDF worker stayed busy, so the file was not read")?;
        let mut child = Command::new(&self.program)
            .arg(WORKER)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("the PDF worker did not start: {e}"))?;
        let (Some(mut stdin), Some(mut stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(stop(&mut child, "the PDF worker could not be reached"));
        };
        // Written and read on threads of their own, so a stuck worker cannot hold the caller
        // past the wait; a stopped worker ends both.
        let Ok(writer) = std::thread::Builder::new()
            .name("pdf-worker-in".into())
            .spawn(move || stdin.write_all(&request))
        else {
            return Err(stop(&mut child, "no thread to talk to the PDF worker"));
        };
        let Ok(reader) = std::thread::Builder::new()
            .name("pdf-worker-out".into())
            .spawn(move || {
                let mut out = Vec::new();
                (&mut stdout)
                    .take(MOST_OUT)
                    .read_to_end(&mut out)
                    .map(|_| out)
            })
        else {
            return Err(stop(&mut child, "no thread to talk to the PDF worker"));
        };
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if started.elapsed() < self.wait => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                _ => {
                    return Err(stop(
                        &mut child,
                        "the PDF worker took too long and was stopped",
                    ));
                }
            }
        };
        let _ = writer.join();
        let out = reader
            .join()
            .map_err(|_| "the PDF worker's answer could not be read")?
            .map_err(|e| format!("the PDF worker's answer could not be read: {e}"))?;
        if status.success() {
            Ok(out)
        } else {
            Err("the PDF worker stopped: the file took too much memory or time".into())
        }
    }
}

/// Stops a worker and collects it, so none is left behind.
fn stop(child: &mut Child, why: &str) -> String {
    let _ = child.kill();
    let _ = child.wait();
    why.to_owned()
}

/// A worker's place, given back when dropped.
struct Turn<'a>(&'a PdfWorkers);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut running = self
            .0
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *running -= 1;
        self.0.freed.notify_one();
    }
}

impl Isolation for PdfWorkers {
    fn run(&self, request: Vec<u8>) -> Result<Vec<u8>, String> {
        // Only our own words: never the file, its name or its password.
        self.read(request).inspect_err(|reason| {
            tracing::warn!(reason = %reason, "a PDF could not be read in a worker");
        })
    }
}

/// The worker: caps its memory and processor time, answers the request on its input, and
/// ends. Run it first thing in `main` when the first argument is [`WORKER`]; `cap_heap`
/// limits the program's allocator to the bytes given (see the server's `main`) and says
/// whether it did.
pub fn work(cap_heap: impl FnOnce(usize) -> bool) -> ExitCode {
    // A stopped worker leaves no core file: it would hold the statement and its password.
    // (Windows writes no crash dump of a program unless told to.)
    #[cfg(unix)]
    if rlimit::Resource::CORE.set(0, 0).is_err() {
        return ExitCode::FAILURE;
    }
    let Ok(heap) = usize::try_from(MEMORY) else {
        return ExitCode::FAILURE;
    };
    if !cap_heap(heap) {
        return ExitCode::FAILURE;
    }
    #[cfg(target_os = "linux")]
    if rlimit::Resource::AS.set(2 * MEMORY, 2 * MEMORY).is_err() {
        return ExitCode::FAILURE;
    }
    // On Windows there is no such limit; the caller stops a worker after its wait anyway.
    #[cfg(unix)]
    if rlimit::Resource::CPU.set(CPU_SECONDS, CPU_SECONDS).is_err() {
        return ExitCode::FAILURE;
    }
    let mut input = Vec::new();
    if std::io::stdin()
        .take(MOST_IN)
        .read_to_end(&mut input)
        .is_err()
    {
        return ExitCode::FAILURE;
    }
    let answer = dhan_pdf::serve(&input);
    match std::io::stdout().write_all(&answer) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

/// From now on, every PDF this process opens is read by workers of this program, which must
/// call [`work`] when started with [`WORKER`].
///
/// # Errors
/// When the program's own path cannot be read; files are then read in this process.
pub fn read_in_workers() -> std::io::Result<()> {
    dhan_pdf::read_apart(Box::new(PdfWorkers::of_this_program()?));
    Ok(())
}
