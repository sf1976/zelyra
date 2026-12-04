//! Shared runtime and effect policy values used by the interpreter backends.

use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileSystemPolicy {
    pub base_dir: PathBuf,
    pub read_roots: Vec<PathBuf>,
    pub write_roots: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkPolicy {
    pub allowed_hosts: Vec<String>,
    pub timeout_ms: u64,
    pub max_response_bytes: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessPolicy {
    pub allowed_commands: Vec<String>,
    pub timeout_ms: u64,
    pub max_output_bytes: usize,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct MailPolicy {
    pub host: Option<String>,
    pub port: Option<u16>,
    pub security: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
    pub ca_certificate_pem: Option<Vec<u8>>,
    pub from: Option<String>,
    /// Optional server-owned SMTP accounts grouped by tenant and operator
    /// assigned account ID. When non-empty, delivery requires a verified tenant
    /// and never falls back to the project account.
    pub tenant_accounts: HashMap<i64, HashMap<String, MailAccount>>,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct MailAccount {
    pub host: String,
    pub port: u16,
    pub security: String,
    pub username: Option<String>,
    pub password: Option<String>,
    pub ca_certificate_pem: Option<Vec<u8>>,
    pub from: String,
    /// Exact public HTTPS callback URL registered with Mailchimp Transactional.
    pub mandrill_webhook_url: Option<String>,
    /// Per-webhook signing key from Mailchimp Transactional, redacted and zeroized.
    pub mandrill_webhook_key: Option<String>,
}

impl fmt::Debug for MailAccount {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MailAccount")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("security", &self.security)
            .field("username", &self.username.as_ref().map(|_| "<redacted>"))
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field(
                "ca_certificate_pem",
                &self.ca_certificate_pem.as_ref().map(|_| "<configured>"),
            )
            .field("from", &self.from)
            .field(
                "mandrill_webhook_url",
                &self.mandrill_webhook_url.as_ref().map(|_| "<configured>"),
            )
            .field(
                "mandrill_webhook_key",
                &self.mandrill_webhook_key.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

impl Drop for MailAccount {
    fn drop(&mut self) {
        if let Some(username) = &mut self.username {
            zeroize::Zeroize::zeroize(username);
        }
        if let Some(password) = &mut self.password {
            zeroize::Zeroize::zeroize(password);
        }
        if let Some(key) = &mut self.mandrill_webhook_key {
            zeroize::Zeroize::zeroize(key);
        }
    }
}

impl fmt::Debug for MailPolicy {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MailPolicy")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("security", &self.security)
            .field("username", &self.username.as_ref().map(|_| "<redacted>"))
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field(
                "ca_certificate_pem",
                &self.ca_certificate_pem.as_ref().map(|_| "<configured>"),
            )
            .field("from", &self.from)
            .field("tenant_accounts", &self.tenant_accounts)
            .finish()
    }
}

impl Drop for MailPolicy {
    fn drop(&mut self) {
        if let Some(username) = &mut self.username {
            zeroize::Zeroize::zeroize(username);
        }
        if let Some(password) = &mut self.password {
            zeroize::Zeroize::zeroize(password);
        }
        self.tenant_accounts.clear();
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct RuntimePolicy {
    pub filesystem: Option<FileSystemPolicy>,
    pub network: Option<NetworkPolicy>,
    pub process: Option<ProcessPolicy>,
    pub mail: Option<MailPolicy>,
    /// Optional statement and expression evaluation budget for CLI, sandbox,
    /// and untrusted-code runs.
    /// `None` leaves long-running server handlers unrestricted.
    pub step_budget: Option<usize>,
    /// Maximum language function-call depth. All runtimes hard-cap this at 500,
    /// including callers that construct policies through the Rust embedding API.
    pub max_stack_depth: Option<usize>,
    /// Validated package settings, scoped to the source file that owns them.
    /// Values are redacted in Debug output and zeroized when released.
    pub package_settings: Option<PackageSettings>,
}
