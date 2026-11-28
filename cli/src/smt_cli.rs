use std::{
    io::{Read, Write},
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use zelyra_runtime::{parse_smt_solver_response, SmtSolverResponse};

const MAX_SOLVER_OUTPUT_BYTES: usize = 64 * 1024;

#[cfg(unix)]
struct SolverProcessTree;

#[cfg(unix)]
impl SolverProcessTree {
    fn prepare(command: &mut Command) -> std::io::Result<Self> {
        use std::os::unix::process::CommandExt;

        command.process_group(0);
        Ok(Self)
    }

    fn attach(&self, _child: &Child) -> bool {
        true
    }

    fn try_wait(&self, child: &mut Child) -> std::io::Result<Option<ExitStatus>> {
        use std::mem::MaybeUninit;

        let mut information = MaybeUninit::<libc::siginfo_t>::zeroed();
        let result = unsafe {
            libc::waitid(
                libc::P_PID,
                child.id() as libc::id_t,
                information.as_mut_ptr(),
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        if result != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let information = unsafe { information.assume_init() };
        if unsafe { information.si_pid() } == 0 {
            return Ok(None);
        }

        // WNOWAIT keeps the child PID reserved until the group is killed,
        // avoiding a PID-reuse race between observing exit and signaling the
        // process group.
        self.terminate(child);
        child.wait().map(Some)
    }

    fn terminate(&self, child: &mut Child) {
        let process_group = child.id() as libc::pid_t;
        // The solver and its descendants share this group unless they
        // deliberately escape it. Kill the group so inherited pipes cannot
        // keep the output reader threads blocked after a timeout or exit.
        let _ = unsafe { libc::kill(-process_group, libc::SIGKILL) };
        let _ = child.kill();
    }
}

#[cfg(windows)]
struct SolverProcessTree(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl SolverProcessTree {
    fn prepare(_command: &mut Command) -> std::io::Result<Self> {
        use windows_sys::Win32::{
            Foundation::HANDLE,
            System::JobObjects::{
                CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            },
        };

        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if job.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let mut information = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        information.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let configured = unsafe {
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&information as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if configured == 0 {
            unsafe { windows_sys::Win32::Foundation::CloseHandle(job) };
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self(job as HANDLE))
    }

    fn attach(&self, child: &Child) -> bool {
        use std::os::windows::io::AsRawHandle;
        unsafe {
            windows_sys::Win32::System::JobObjects::AssignProcessToJobObject(
                self.0,
                child.as_raw_handle().cast(),
            ) != 0
        }
    }

    fn try_wait(&self, child: &mut Child) -> std::io::Result<Option<ExitStatus>> {
        let status = child.try_wait()?;
        if status.is_some() {
            self.terminate(child);
        }
        Ok(status)
    }

    fn terminate(&self, child: &mut Child) {
        let _ = unsafe { windows_sys::Win32::System::JobObjects::TerminateJobObject(self.0, 1) };
        let _ = child.kill();
    }
}

#[cfg(windows)]
impl Drop for SolverProcessTree {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

#[cfg(not(any(unix, windows)))]
struct SolverProcessTree;

#[cfg(not(any(unix, windows)))]
impl SolverProcessTree {
    fn prepare(_command: &mut Command) -> std::io::Result<Self> {
        Ok(Self)
    }

    fn attach(&self, _child: &Child) -> bool {
        true
    }

    fn try_wait(&self, child: &mut Child) -> std::io::Result<Option<ExitStatus>> {
        child.try_wait()
    }

    fn terminate(&self, child: &mut Child) {
        let _ = child.kill();
    }
}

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
    let mut command = Command::new(executable);
    command
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let process_tree = match SolverProcessTree::prepare(&mut command) {
        Ok(process_tree) => process_tree,
        Err(_) => {
            return SolverRun {
                status: SolverStatus::Error,
                detail: "could not prepare process isolation for the configured solver",
            }
        }
    };
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(_) => {
            return SolverRun {
                status: SolverStatus::Error,
                detail: "could not start the configured solver",
            }
        }
    };
    if !process_tree.attach(&child) {
        process_tree.terminate(&mut child);
        let _ = child.wait();
        return SolverRun {
            status: SolverStatus::Error,
            detail: "could not attach the configured solver to process isolation",
        };
    }

    let Some(stdout) = child.stdout.take() else {
        process_tree.terminate(&mut child);
        let _ = child.wait();
        return SolverRun {
            status: SolverStatus::Error,
            detail: "could not capture solver output",
        };
    };
    let Some(stderr) = child.stderr.take() else {
        process_tree.terminate(&mut child);
        let _ = child.wait();
        return SolverRun {
            status: SolverStatus::Error,
            detail: "could not capture solver diagnostics",
        };
    };
    let stdout_reader = thread::spawn(move || read_capped(stdout));
    let stderr_reader = thread::spawn(move || read_capped(stderr));
    let Some(mut stdin) = child.stdin.take() else {
        process_tree.terminate(&mut child);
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
        match process_tree.try_wait(&mut child) {
            Ok(Some(status)) => break Some(status),
            Ok(None) if start.elapsed() < timeout => thread::sleep(Duration::from_millis(5)),
            Ok(None) => {
                process_tree.terminate(&mut child);
                let _ = child.wait();
                break None;
            }
            Err(_) => {
                process_tree.terminate(&mut child);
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn timeout_kills_solver_descendants_holding_output_pipes() {
        let start = Instant::now();
        let result = run_solver(
            Path::new("/bin/sh"),
            &["-c".into(), "(sleep 5) &\nsleep 5".into()],
            Duration::from_millis(50),
            "(check-sat)\n(exit)\n",
        );

        assert_eq!(result.status, SolverStatus::Timeout);
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "process-group timeout took {:?}",
            start.elapsed()
        );
    }

    #[test]
    fn successful_solver_exit_does_not_wait_for_background_descendants() {
        let start = Instant::now();
        let result = run_solver(
            Path::new("/bin/sh"),
            &[
                "-c".into(),
                "(sleep 5) &\ncat >/dev/null\nprintf 'sat\\n'".into(),
            ],
            Duration::from_secs(1),
            "(check-sat)\n(exit)\n",
        );

        assert_eq!(result.status, SolverStatus::Sat);
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "descendant pipe cleanup took {:?}",
            start.elapsed()
        );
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
