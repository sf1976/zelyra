use std::{
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use zelyra_runtime::{parse_smt_solver_response, SmtSolverResponse};

const MAX_SOLVER_OUTPUT_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SolverStatus {
    Sat,
    Unsat,
    Unknown,
    Timeout,
    Error,
    Malformed,
}

impl SolverStatus {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Sat => "SAT",
            Self::Unsat => "UNSAT",
            Self::Unknown => "UNKNOWN",
            Self::Timeout => "TIMEOUT",
            Self::Error => "SOLVER_ERROR",
            Self::Malformed => "MALFORMED_RESPONSE",
        }
    }

    pub(super) const fn evidence_class(self) -> &'static str {
        match self {
            Self::Sat | Self::Unsat => "ASSUMED",
            Self::Unknown | Self::Timeout | Self::Error | Self::Malformed => "UNVERIFIED",
        }
    }
}

#[derive(Debug)]
pub(super) struct SolverRun {
    pub(super) status: SolverStatus,
    pub(super) detail: &'static str,
}

pub(super) fn run_solver(
    executable: &Path,
    arguments: &[String],
    timeout: Duration,
    query: &str,
) -> SolverRun {
    let mut child = match Command::new(executable)
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(_) => {
            return SolverRun {
                status: SolverStatus::Error,
                detail: "could not start the configured solver",
            }
        }
    };

    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return SolverRun {
            status: SolverStatus::Error,
            detail: "could not capture solver output",
        };
    };
    let Some(stderr) = child.stderr.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return SolverRun {
            status: SolverStatus::Error,
            detail: "could not capture solver diagnostics",
        };
    };
    let stdout_reader = thread::spawn(move || read_capped(stdout));
    let stderr_reader = thread::spawn(move || read_capped(stderr));
    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return SolverRun {
            status: SolverStatus::Error,
            detail: "could not send a query to the solver",
        };
    };
    let (writer_tx, writer_rx) = mpsc::channel();
    let query = query.to_owned();
    let writer = thread::spawn(move || {
        let result = stdin.write_all(query.as_bytes());
        let _ = writer_tx.send(result.is_ok());
    });

    let start = Instant::now();
    let mut wait_error = false;
    let exit_status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if start.elapsed() < timeout => thread::sleep(Duration::from_millis(5)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                wait_error = true;
                break None;
            }
        }
    };

    if wait_error {
        let _ = writer.join();
        let _ = stdout_reader.join();
        let _ = stderr_reader.join();
        return SolverRun {
            status: SolverStatus::Error,
            detail: "could not wait for the solver process",
        };
    }
    if exit_status.is_none() {
        let _ = writer.join();
        let _ = stdout_reader.join();
        let _ = stderr_reader.join();
        return SolverRun {
            status: SolverStatus::Timeout,
            detail: "solver exceeded the configured timeout",
        };
    }
    if writer_rx.recv_timeout(Duration::from_millis(50)) != Ok(true) {
        let _ = writer.join();
        let _ = stdout_reader.join();
        let _ = stderr_reader.join();
        return SolverRun {
            status: SolverStatus::Error,
            detail: "solver exited before accepting the query",
        };
    }
    let _ = writer.join();
    let status = exit_status.expect("checked above");
    if !status.success() {
        let _ = stdout_reader.join();
        let _ = stderr_reader.join();
        return SolverRun {
            status: SolverStatus::Error,
            detail: "solver exited with a failure status",
        };
    }

    let stdout = match stdout_reader.join() {
        Ok(output) => output,
        Err(_) => {
            return SolverRun {
                status: SolverStatus::Error,
                detail: "could not read solver output",
            }
        }
    };
    let _ = stderr_reader.join();
    if stdout.truncated {
        return SolverRun {
            status: SolverStatus::Malformed,
            detail: "solver output exceeded the 64 KiB limit",
        };
    }
    let response = String::from_utf8_lossy(&stdout.bytes);
    match parse_smt_solver_response(&response) {
        SmtSolverResponse::Sat => SolverRun {
            status: SolverStatus::Sat,
            detail: "the solver reports a satisfying assignment",
        },
        SmtSolverResponse::Unsat => SolverRun {
            status: SolverStatus::Unsat,
            detail: "the solver reports no satisfying assignment",
        },
        SmtSolverResponse::Unknown => SolverRun {
            status: SolverStatus::Unknown,
            detail: "the solver could not decide the query",
        },
        SmtSolverResponse::Malformed => SolverRun {
            status: SolverStatus::Malformed,
            detail: "solver output was not exactly sat, unsat, or unknown",
        },
    }
}

struct CappedOutput {
    bytes: Vec<u8>,
    truncated: bool,
}

fn read_capped(mut reader: impl Read) -> CappedOutput {
    let mut bytes = Vec::new();
    let mut truncated = false;
    let mut buffer = [0_u8; 8192];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(count) => {
                let available = MAX_SOLVER_OUTPUT_BYTES.saturating_sub(bytes.len());
                let stored = count.min(available);
                bytes.extend_from_slice(&buffer[..stored]);
                truncated |= stored < count;
            }
        }
    }
    CappedOutput { bytes, truncated }
}
