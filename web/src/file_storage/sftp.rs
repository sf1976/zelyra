use super::{
    create_private_file, detect_media_type, is_canonical_uuid, random_uuid, FileStorage,
    FileStorageBackend, FileStorageCapabilities, FileStorageError, StagedFileUpload, StoredFile,
    VerifiedFileStream, MAX_UPLOAD_BYTES,
};
use russh::{
    client::{self, Handle},
    keys::{HashAlg, PublicKeyOrCertificate},
};
use russh_sftp::{client::SftpSession, protocol::OpenFlags};
use sha2::{Digest, Sha256};
use std::{
    fmt,
    fs::{self, File},
    io::{self, Read, Seek},
    net::{IpAddr, SocketAddr, ToSocketAddrs},
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    runtime::Runtime,
};
use zeroize::Zeroize;

const SFTP_MANIFEST_MAX_BYTES: u64 = 512;
const SFTP_LIST_PAGE_MAX: usize = 128;
const SFTP_LIST_SCAN_MAX: usize = 10_000;
const SFTP_REMOTE_TIMEOUT: Duration = Duration::from_secs(30);

/// Server-owned credentials and a mandatory SHA-256 SSH host-key pin.
pub struct SftpStorageConfig {
    host: String,
    port: u16,
    username: String,
    password: String,
    host_key_sha256: String,
    root: String,
}

impl SftpStorageConfig {
    pub fn new(
        host: impl Into<String>,
        port: u16,
        username: impl Into<String>,
        password: impl Into<String>,
        host_key_sha256: impl Into<String>,
        root: impl Into<String>,
    ) -> Self {
        Self {
            host: host.into(),
            port,
            username: username.into(),
            password: password.into(),
            host_key_sha256: host_key_sha256.into(),
            root: root.into(),
        }
    }
}

impl Drop for SftpStorageConfig {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}

impl fmt::Debug for SftpStorageConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SftpStorageConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &"<redacted>")
            .field("password", &"<redacted>")
            .field("host_key_sha256", &self.host_key_sha256)
            .field("root", &self.root)
            .finish()
    }
}

struct SftpConnectionConfig {
    addresses: Vec<SocketAddr>,
    username: String,
    password: String,
    host_key_sha256: String,
    root: String,
}

impl Drop for SftpConnectionConfig {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}

/// SFTP backend. DNS addresses are resolved once during setup, and the SSH
/// host key must match the configured SHA-256 fingerprint on every connection.
pub struct SftpStorageBackend {
    config: Arc<SftpConnectionConfig>,
    runtime: Arc<Runtime>,
}

impl SftpStorageBackend {
    pub fn new(mut config: SftpStorageConfig) -> Result<Self, FileStorageError> {
        if config.port == 0
            || config.host.trim().is_empty()
            || config.host.len() > 253
            || config.host.chars().any(char::is_control)
            || config.username.trim().is_empty()
            || config.username.len() > 128
            || config.username.chars().any(char::is_control)
            || config.password.is_empty()
            || config.password.len() > 1024
            || !valid_sha256_fingerprint(&config.host_key_sha256)
        {
            return Err(FileStorageError(
                "SFTP storage configuration is incomplete or invalid".into(),
            ));
        }
        let root = normalize_remote_root(&config.root)?;
        let mut addresses = (config.host.as_str(), config.port)
            .to_socket_addrs()
            .map_err(|_| FileStorageError("SFTP endpoint DNS lookup failed".into()))?
            .collect::<Vec<_>>();
        addresses.sort_unstable();
        addresses.dedup();
        if addresses.is_empty()
            || addresses
                .iter()
                .any(|address| !valid_sftp_endpoint_ip(address.ip()))
        {
            return Err(FileStorageError(
                "SFTP endpoint resolves to an address outside its network policy".into(),
            ));
        }
        let runtime = shared_runtime()?;
        let connection = Arc::new(SftpConnectionConfig {
            addresses,
            username: std::mem::take(&mut config.username),
            password: std::mem::take(&mut config.password),
            host_key_sha256: std::mem::take(&mut config.host_key_sha256),
            root,
        });
        Ok(Self {
            config: connection,
            runtime,
        })
    }

    fn connect(&self) -> Result<(Handle<PinnedHostKey>, SftpSession), FileStorageError> {
        self.runtime.block_on(connect_sftp(&self.config))
    }

    fn tenant_path(&self, tenant_id: i64) -> Result<String, FileStorageError> {
        if tenant_id < 0 {
            return Err(FileStorageError(
                "tenant id must be a non-negative integer".into(),
            ));
        }
        Ok(format!("{}/tenants/{tenant_id}", self.config.root))
    }

    fn read_file_metadata(
        &self,
        sftp: &SftpSession,
        tenant_id: i64,
        file_ref: &str,
        max_size_bytes: u64,
    ) -> Result<StoredFile, FileStorageError> {
        if !is_canonical_uuid(file_ref) || max_size_bytes == 0 || max_size_bytes > MAX_UPLOAD_BYTES
        {
            return Err(FileStorageError(
                "SFTP FileRef or size limit is invalid".into(),
            ));
        }
        let tenant_path = self.tenant_path(tenant_id)?;
        self.runtime
            .block_on(validate_remote_directory(sftp, &tenant_path))?;
        let base = format!("{}/{}", self.tenant_path(tenant_id)?, file_ref);
        let manifest_path = format!("{base}.meta");
        let manifest_metadata = self
            .runtime
            .block_on(sftp.symlink_metadata(&manifest_path))
            .map_err(|_| FileStorageError("stored SFTP manifest is unavailable".into()))?;
        if !manifest_metadata.file_type().is_file()
            || manifest_metadata.len() > SFTP_MANIFEST_MAX_BYTES
        {
            return Err(FileStorageError(
                "stored SFTP manifest is not a bounded regular file".into(),
            ));
        }
        let bytes = self.runtime.block_on(async {
            let file = sftp
                .open(&manifest_path)
                .await
                .map_err(|_| FileStorageError("stored SFTP manifest is unavailable".into()))?;
            let mut bytes = Vec::with_capacity(manifest_metadata.len() as usize);
            file.take(SFTP_MANIFEST_MAX_BYTES + 1)
                .read_to_end(&mut bytes)
                .await
                .map_err(|_| FileStorageError("stored SFTP manifest is unavailable".into()))?;
            Ok::<_, FileStorageError>(bytes)
        })?;
        if bytes.len() as u64 != manifest_metadata.len()
            || bytes.len() as u64 > SFTP_MANIFEST_MAX_BYTES
        {
            return Err(FileStorageError("stored SFTP manifest is invalid".into()));
        }
        let manifest = std::str::from_utf8(&bytes)
            .map_err(|_| FileStorageError("stored SFTP manifest is invalid".into()))?;
        let mut fields = manifest.lines();
        let media_type = match fields.next().unwrap_or_default() {
            "application/pdf" => "application/pdf",
            "image/png" => "image/png",
            "image/jpeg" => "image/jpeg",
            _ => return Err(FileStorageError("stored SFTP manifest is invalid".into())),
        };
        let size_bytes = fields
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|size| *size > 0 && *size <= max_size_bytes && *size <= MAX_UPLOAD_BYTES)
            .ok_or_else(|| FileStorageError("stored SFTP manifest is invalid".into()))?;
        let sha256 = fields.next().unwrap_or_default();
        if fields.next().is_some() || !super::is_sha256_hex(sha256) {
            return Err(FileStorageError("stored SFTP manifest is invalid".into()));
        }
        let object_metadata = self
            .runtime
            .block_on(sftp.symlink_metadata(&base))
            .map_err(|_| FileStorageError("stored SFTP file is unavailable".into()))?;
        if !object_metadata.file_type().is_file()
            || object_metadata.len() != size_bytes
            || object_metadata.len() > MAX_UPLOAD_BYTES
        {
            return Err(FileStorageError(
                "stored SFTP file size or type does not match its manifest".into(),
            ));
        }
        Ok(StoredFile {
            file_ref: file_ref.to_owned(),
            tenant_id,
            media_type,
            size_bytes,
            sha256: sha256.to_owned(),
        })
    }
}

impl fmt::Debug for SftpStorageBackend {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SftpStorageBackend")
            .field("configured", &true)
            .field("username", &"<redacted>")
            .field("host_key_sha256", &self.config.host_key_sha256)
            .field("root", &self.config.root)
            .finish()
    }
}

#[derive(Clone)]
struct PinnedHostKey(String);

impl client::Handler for PinnedHostKey {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        Ok(server_public_key
            .public_key()
            .fingerprint(HashAlg::Sha256)
            .to_string()
            == self.0)
    }
}

async fn connect_sftp(
    config: &SftpConnectionConfig,
) -> Result<(Handle<PinnedHostKey>, SftpSession), FileStorageError> {
    let client_config = Arc::new(client::Config {
        inactivity_timeout: Some(Duration::from_secs(60)),
        keepalive_interval: Some(Duration::from_secs(20)),
        keepalive_max: 3,
        nodelay: true,
        ..Default::default()
    });
    let mut session = None;
    for address in &config.addresses {
        let connect = tokio::time::timeout(
            Duration::from_secs(10),
            client::connect(
                Arc::clone(&client_config),
                *address,
                PinnedHostKey(config.host_key_sha256.clone()),
            ),
        )
        .await;
        if let Ok(Ok(handle)) = connect {
            session = Some(handle);
            break;
        }
    }
    let mut session = session.ok_or_else(|| {
        FileStorageError("SFTP connection or pinned host-key verification failed".into())
    })?;
    let authenticated = tokio::time::timeout(
        Duration::from_secs(10),
        session.authenticate_password(&config.username, &config.password),
    )
    .await
    .ok()
    .and_then(Result::ok)
    .is_some_and(|result| result.success());
    if !authenticated {
        return Err(FileStorageError("SFTP authentication failed".into()));
    }
    let channel = tokio::time::timeout(Duration::from_secs(10), async {
        let channel = session
            .channel_open_session()
            .await
            .map_err(|_| FileStorageError("SFTP subsystem could not be opened".into()))?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(|_| FileStorageError("SFTP subsystem could not be opened".into()))?;
        Ok::<_, FileStorageError>(channel)
    })
    .await
    .map_err(|_| FileStorageError("SFTP subsystem timed out".into()))??;
    let sftp = tokio::time::timeout(SFTP_REMOTE_TIMEOUT, SftpSession::new(channel.into_stream()))
        .await
        .map_err(|_| FileStorageError("SFTP subsystem initialization timed out".into()))?
        .map_err(|_| FileStorageError("SFTP subsystem could not be initialized".into()))?;
    sftp.set_timeout(SFTP_REMOTE_TIMEOUT.as_secs());
    Ok((session, sftp))
}

fn shared_runtime() -> Result<Arc<Runtime>, FileStorageError> {
    static RUNTIME: OnceLock<Result<Arc<Runtime>, String>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .map(Arc::new)
                .map_err(|_| "SFTP runtime could not be initialized".to_owned())
        })
        .clone()
        .map_err(FileStorageError)
}

fn normalize_remote_root(root: &str) -> Result<String, FileStorageError> {
    let segments = root
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>();
    if !root.starts_with('/')
        || segments.is_empty()
        || segments.iter().any(|segment| {
            *segment == "."
                || *segment == ".."
                || !segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
        })
    {
        return Err(FileStorageError(
            "SFTP root must be an absolute path of safe segments".into(),
        ));
    }
    Ok(format!("/{}", segments.join("/")))
}

fn valid_sha256_fingerprint(fingerprint: &str) -> bool {
    fingerprint.len() == 50
        && fingerprint.starts_with("SHA256:")
        && fingerprint[7..]
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/')
}

fn valid_sftp_endpoint_ip(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            !address.is_unspecified()
                && !address.is_multicast()
                && !address.is_link_local()
                && !address.is_broadcast()
        }
        IpAddr::V6(address) => {
            !address.is_unspecified() && !address.is_multicast() && !address.is_unicast_link_local()
        }
    }
}

fn remote_tenant_path(
    config: &SftpConnectionConfig,
    tenant_id: i64,
) -> Result<String, FileStorageError> {
    if tenant_id < 0 {
        return Err(FileStorageError(
            "tenant id must be a non-negative integer".into(),
        ));
    }
    Ok(format!("{}/tenants/{tenant_id}", config.root))
}

async fn ensure_remote_directory(sftp: &SftpSession, path: &str) -> Result<(), FileStorageError> {
    let mut current = String::new();
    for segment in path.split('/').filter(|segment| !segment.is_empty()) {
        current.push('/');
        current.push_str(segment);
        if sftp
            .try_exists(&current)
            .await
            .map_err(|_| FileStorageError("SFTP directory state is unavailable".into()))?
        {
            let metadata = sftp
                .symlink_metadata(&current)
                .await
                .map_err(|_| FileStorageError("SFTP directory state is unavailable".into()))?;
            if !metadata.file_type().is_dir() {
                return Err(FileStorageError(
                    "SFTP storage path is not a directory".into(),
                ));
            }
        } else if let Err(error) = sftp.create_dir(&current).await {
            if !sftp.try_exists(&current).await.unwrap_or(false) {
                let _ = error;
                return Err(FileStorageError(
                    "SFTP directory could not be created".into(),
                ));
            }
        }
    }
    Ok(())
}

async fn validate_remote_directory(sftp: &SftpSession, path: &str) -> Result<(), FileStorageError> {
    let mut current = String::new();
    for segment in path.split('/').filter(|segment| !segment.is_empty()) {
        current.push('/');
        current.push_str(segment);
        let metadata = sftp
            .symlink_metadata(&current)
            .await
            .map_err(|_| FileStorageError("SFTP storage path is unavailable".into()))?;
        if !metadata.file_type().is_dir() {
            return Err(FileStorageError(
                "SFTP storage path contains a non-directory component".into(),
            ));
        }
    }
    Ok(())
}

fn create_private_staging_root() -> Result<PathBuf, FileStorageError> {
    let root = std::env::temp_dir().join(format!("zelyra-sftp-{}", random_uuid()?));
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&root).map_err(|_| {
        FileStorageError("private SFTP staging directory could not be created".into())
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).map_err(|_| {
            let _ = fs::remove_dir(&root);
            FileStorageError("private SFTP staging directory could not be protected".into())
        })?;
    }
    Ok(root)
}

struct SftpStagedUpload {
    config: Arc<SftpConnectionConfig>,
    runtime: Arc<Runtime>,
    metadata: StoredFile,
    staging_object: String,
    staging_manifest: String,
    final_object: String,
    final_manifest: String,
    local_staged: Option<super::StagedUpload>,
    local_root: Option<PathBuf>,
    remote_staging_present: bool,
}

impl fmt::Debug for SftpStagedUpload {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SftpStagedUpload")
            .field("tenant_id", &self.metadata.tenant_id)
            .field("size_bytes", &self.metadata.size_bytes)
            .finish()
    }
}

impl StagedFileUpload for SftpStagedUpload {
    fn metadata(&self) -> &StoredFile {
        &self.metadata
    }

    fn publish(mut self: Box<Self>) -> Result<StoredFile, FileStorageError> {
        let (_session, sftp) = self.runtime.block_on(connect_sftp(&self.config))?;
        self.runtime.block_on(async {
            sftp.rename(&self.staging_object, &self.final_object)
                .await
                .map_err(|_| FileStorageError("SFTP file publication failed".into()))?;
            if sftp
                .rename(&self.staging_manifest, &self.final_manifest)
                .await
                .is_err()
            {
                let _ = sftp.remove_file(&self.final_object).await;
                return Err(FileStorageError("SFTP manifest publication failed".into()));
            }
            Ok::<_, FileStorageError>(())
        })?;
        self.remote_staging_present = false;
        let metadata = self.metadata.clone();
        self.remove_local_staging();
        Ok(metadata)
    }
}

impl SftpStagedUpload {
    fn remove_local_staging(&mut self) {
        self.local_staged.take();
        if let Some(root) = self.local_root.take() {
            let _ = fs::remove_dir_all(root);
        }
    }
}

impl Drop for SftpStagedUpload {
    fn drop(&mut self) {
        self.remove_local_staging();
        if !self.remote_staging_present {
            return;
        }
        let config = Arc::clone(&self.config);
        let object = self.staging_object.clone();
        let manifest = self.staging_manifest.clone();
        self.runtime.spawn(async move {
            if let Ok((_session, sftp)) = connect_sftp(&config).await {
                let _ = sftp.remove_file(object).await;
                let _ = sftp.remove_file(manifest).await;
            }
        });
    }
}

struct VerifiedSftpFile {
    metadata: StoredFile,
    file: Option<File>,
    temp_path: Option<PathBuf>,
}

impl fmt::Debug for VerifiedSftpFile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("VerifiedSftpFile")
            .field("tenant_id", &self.metadata.tenant_id)
            .field("size_bytes", &self.metadata.size_bytes)
            .finish()
    }
}

impl Read for VerifiedSftpFile {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.file
            .as_mut()
            .ok_or_else(|| io::Error::other("verified SFTP stream is closed"))?
            .read(output)
    }
}

impl VerifiedFileStream for VerifiedSftpFile {
    fn metadata(&self) -> &StoredFile {
        &self.metadata
    }
}

impl Drop for VerifiedSftpFile {
    fn drop(&mut self) {
        self.file.take();
        if let Some(path) = self.temp_path.take() {
            let _ = fs::remove_file(path);
        }
    }
}

impl FileStorageBackend for SftpStorageBackend {
    fn capabilities(&self) -> FileStorageCapabilities {
        FileStorageCapabilities {
            metadata: true,
            streaming_reads: true,
            streaming_writes: true,
            // russh-sftp 4.x materializes the complete directory response
            // before returning. Do not expose an unbounded listing operation.
            listing: true,
            deletion: true,
            versioning: false,
            immutable_retention: false,
            atomic_publish: false,
        }
    }

    fn metadata_upload(
        &self,
        tenant_id: i64,
        file_ref: &str,
        max_size_bytes: u64,
    ) -> Result<StoredFile, FileStorageError> {
        let (_session, sftp) = self.connect()?;
        self.read_file_metadata(&sftp, tenant_id, file_ref, max_size_bytes)
    }

    fn list_uploads(
        &self,
        tenant_id: i64,
        after_file_ref: Option<&str>,
        limit: usize,
        max_size_bytes: u64,
    ) -> Result<super::FileStoragePage, FileStorageError> {
        if !(1..=SFTP_LIST_PAGE_MAX).contains(&limit)
            || max_size_bytes == 0
            || max_size_bytes > MAX_UPLOAD_BYTES
        {
            return Err(FileStorageError(
                "SFTP file listing limits are invalid".into(),
            ));
        }
        if after_file_ref.is_some_and(|cursor| !is_canonical_uuid(cursor)) {
            return Err(FileStorageError(
                "SFTP file listing cursor is invalid".into(),
            ));
        }
        let tenant_path = remote_tenant_path(&self.config, tenant_id)?;
        let (_session, sftp) = self.connect()?;
        let exists = self
            .runtime
            .block_on(sftp.try_exists(&tenant_path))
            .map_err(|_| FileStorageError("SFTP tenant namespace is unavailable".into()))?;
        if !exists {
            return Ok(super::FileStoragePage::default());
        }
        self.runtime
            .block_on(validate_remote_directory(&sftp, &tenant_path))?;
        let entries = self
            .runtime
            .block_on(sftp.read_dir_bounded(&tenant_path, SFTP_LIST_SCAN_MAX + 2))
            .map_err(|_| FileStorageError("SFTP tenant listing exceeds its bounded scan".into()))?;
        let mut file_refs = Vec::new();
        for entry in entries {
            let name = entry.file_name();
            let metadata = entry.metadata();
            if name == ".staging" {
                if !metadata.file_type().is_dir() {
                    return Err(FileStorageError("SFTP staging path is invalid".into()));
                }
                continue;
            }
            if !metadata.file_type().is_file() {
                return Err(FileStorageError(
                    "SFTP tenant namespace contains an unsupported entry".into(),
                ));
            }
            if let Some(file_ref) = name.strip_suffix(".meta") {
                if !is_canonical_uuid(file_ref) {
                    return Err(FileStorageError(
                        "SFTP tenant namespace contains an invalid metadata name".into(),
                    ));
                }
                if after_file_ref.is_none_or(|cursor| file_ref > cursor) {
                    file_refs.push(file_ref.to_owned());
                }
            }
        }
        file_refs.sort_unstable();
        let has_more = file_refs.len() > limit;
        file_refs.truncate(limit);
        let files = file_refs
            .into_iter()
            .map(|file_ref| self.read_file_metadata(&sftp, tenant_id, &file_ref, max_size_bytes))
            .collect::<Result<Vec<_>, _>>()?;
        let next_cursor = if has_more {
            files.last().map(|file| file.file_ref.clone())
        } else {
            None
        };
        Ok(super::FileStoragePage { files, next_cursor })
    }

    fn stage_upload(
        &self,
        tenant_id: i64,
        reader: &mut dyn Read,
        max_size_bytes: u64,
        allowed_types: &[String],
    ) -> Result<Box<dyn StagedFileUpload>, FileStorageError> {
        if tenant_id < 0 {
            return Err(FileStorageError("tenant id is invalid".into()));
        }
        let local_root = create_private_staging_root()?;
        let local_storage = match FileStorage::new(&local_root) {
            Ok(storage) => storage,
            Err(error) => {
                let _ = fs::remove_dir_all(&local_root);
                return Err(error);
            }
        };
        let local_staged =
            match local_storage.stage_reader(tenant_id, reader, max_size_bytes, allowed_types) {
                Ok(staged) => staged,
                Err(error) => {
                    let _ = fs::remove_dir_all(&local_root);
                    return Err(error);
                }
            };
        let metadata = local_staged.metadata().clone();
        let tenant_path = remote_tenant_path(&self.config, tenant_id)?;
        let staging_dir = format!("{tenant_path}/.staging");
        let final_object = format!("{tenant_path}/{}", metadata.file_ref);
        let final_manifest = format!("{final_object}.meta");
        let staging_object = format!("{staging_dir}/{}.blob", metadata.file_ref);
        let staging_manifest = format!("{staging_dir}/{}.meta", metadata.file_ref);
        let (_session, sftp) = match self.connect() {
            Ok(connection) => connection,
            Err(error) => {
                drop(local_staged);
                let _ = fs::remove_dir_all(&local_root);
                return Err(error);
            }
        };
        let transfer_result = self.runtime.block_on(async {
            ensure_remote_directory(&sftp, &staging_dir).await?;
            let local_content = local_staged
                .staging_path
                .as_ref()
                .ok_or_else(|| FileStorageError("local SFTP staging file is unavailable".into()))?;
            let mut source = tokio::fs::File::open(local_content)
                .await
                .map_err(|_| FileStorageError("local SFTP staging file is unavailable".into()))?;
            let mut remote = sftp
                .open_with_flags(
                    &staging_object,
                    OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE,
                )
                .await
                .map_err(|_| FileStorageError("SFTP upload staging failed".into()))?;
            tokio::io::copy(&mut source, &mut remote)
                .await
                .map_err(|_| FileStorageError("SFTP upload staging failed".into()))?;
            remote
                .shutdown()
                .await
                .map_err(|_| FileStorageError("SFTP upload staging failed".into()))?;
            let local_manifest = local_staged
                .metadata_staging_path
                .as_ref()
                .ok_or_else(|| FileStorageError("local SFTP manifest is unavailable".into()))?;
            let manifest = fs::read(local_manifest)
                .map_err(|_| FileStorageError("local SFTP manifest is unavailable".into()))?;
            if manifest.len() as u64 > SFTP_MANIFEST_MAX_BYTES {
                return Err(FileStorageError("local SFTP manifest is invalid".into()));
            }
            sftp.write(&staging_manifest, &manifest)
                .await
                .map_err(|_| FileStorageError("SFTP manifest staging failed".into()))?;
            Ok::<_, FileStorageError>(())
        });
        if let Err(error) = transfer_result {
            self.runtime.block_on(async {
                let _ = sftp.remove_file(&staging_object).await;
                let _ = sftp.remove_file(&staging_manifest).await;
            });
            drop(local_staged);
            let _ = fs::remove_dir_all(&local_root);
            return Err(error);
        }
        Ok(Box::new(SftpStagedUpload {
            config: Arc::clone(&self.config),
            runtime: Arc::clone(&self.runtime),
            metadata,
            staging_object,
            staging_manifest,
            final_object,
            final_manifest,
            local_staged: Some(local_staged),
            local_root: Some(local_root),
            remote_staging_present: true,
        }))
    }

    fn open_verified_upload(
        &self,
        tenant_id: i64,
        file_ref: &str,
        max_size_bytes: u64,
    ) -> Result<Box<dyn VerifiedFileStream>, FileStorageError> {
        let (_session, sftp) = self.connect()?;
        let metadata = self.read_file_metadata(&sftp, tenant_id, file_ref, max_size_bytes)?;
        let remote_path = format!(
            "{}/{}",
            remote_tenant_path(&self.config, tenant_id)?,
            file_ref
        );
        let temp_path = std::env::temp_dir().join(format!("zelyra-sftp-read-{}", random_uuid()?));
        let spool = create_private_file(&temp_path).map_err(|_| {
            FileStorageError("verified SFTP download could not be staged locally".into())
        })?;
        let mut spool = tokio::fs::File::from_std(spool);
        let copy_result = self.runtime.block_on(async {
            let mut remote = sftp
                .open(&remote_path)
                .await
                .map_err(|_| FileStorageError("verified SFTP download is unavailable".into()))?;
            let copied = tokio::io::copy(&mut remote, &mut spool)
                .await
                .map_err(|_| FileStorageError("verified SFTP download is unavailable".into()))?;
            spool
                .sync_all()
                .await
                .map_err(|_| FileStorageError("verified SFTP download is unavailable".into()))?;
            Ok::<_, FileStorageError>((copied, spool))
        });
        let (copied, spool) = match copy_result {
            Ok(result) => result,
            Err(error) => {
                let _ = fs::remove_file(&temp_path);
                return Err(error);
            }
        };
        if copied != metadata.size_bytes {
            drop(spool);
            let _ = fs::remove_file(&temp_path);
            return Err(FileStorageError("stored SFTP file size is invalid".into()));
        }
        let spool = spool.into_std();
        drop(spool);
        let mut file = match super::open_private_file(&temp_path) {
            Ok(file) => file,
            Err(_) => {
                let _ = fs::remove_file(&temp_path);
                return Err(FileStorageError(
                    "verified SFTP download could not be opened".into(),
                ));
            }
        };
        let mut digest = Sha256::new();
        let mut prefix = Vec::with_capacity(8);
        let mut buffer = [0_u8; 64 * 1024];
        loop {
            let count = match file.read(&mut buffer) {
                Ok(count) => count,
                Err(_) => {
                    drop(file);
                    let _ = fs::remove_file(&temp_path);
                    return Err(FileStorageError(
                        "verified SFTP download could not be read".into(),
                    ));
                }
            };
            if count == 0 {
                break;
            }
            let prefix_count = 8_usize.saturating_sub(prefix.len()).min(count);
            prefix.extend_from_slice(&buffer[..prefix_count]);
            digest.update(&buffer[..count]);
        }
        if !super::constant_time_hex_eq(&format!("{:x}", digest.finalize()), &metadata.sha256)
            || detect_media_type(&prefix) != Some(metadata.media_type)
            || file.seek(io::SeekFrom::Start(0)).is_err()
        {
            drop(file);
            let _ = fs::remove_file(&temp_path);
            return Err(FileStorageError(
                "stored SFTP file content does not match its manifest".into(),
            ));
        }
        Ok(Box::new(VerifiedSftpFile {
            metadata,
            file: Some(file),
            temp_path: Some(temp_path),
        }))
    }

    fn remove_upload(&self, tenant_id: i64, file_ref: &str) -> Result<(), FileStorageError> {
        let tenant_path = remote_tenant_path(&self.config, tenant_id)?;
        let (_session, sftp) = self.connect()?;
        self.read_file_metadata(&sftp, tenant_id, file_ref, MAX_UPLOAD_BYTES)?;
        let manifest_path = format!("{tenant_path}/{file_ref}.meta");
        let object_path = format!("{tenant_path}/{file_ref}");
        self.runtime
            .block_on(sftp.remove_file(&manifest_path))
            .map_err(|_| FileStorageError("stored SFTP manifest could not be removed".into()))?;
        self.runtime
            .block_on(sftp.remove_file(&object_path))
            .map_err(|_| FileStorageError("stored SFTP file could not be removed".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        normalize_remote_root, valid_sha256_fingerprint, SftpStorageBackend, SftpStorageConfig,
    };
    use crate::file_storage::FileStorageBackend;
    use std::io::Cursor;

    #[test]
    fn sftp_configuration_requires_a_safe_root_and_pinned_key() {
        assert_eq!(
            normalize_remote_root("/srv/zelyra/files").unwrap(),
            "/srv/zelyra/files"
        );
        assert!(normalize_remote_root("relative/root").is_err());
        assert!(normalize_remote_root("/srv/../etc").is_err());
        assert!(valid_sha256_fingerprint(
            "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
        ));
        assert!(!valid_sha256_fingerprint("SHA256:unverified"));
        let config = SftpStorageConfig::new(
            "localhost",
            22,
            "tenant",
            "secret-password",
            "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            "/srv/zelyra",
        );
        assert!(!format!("{config:?}").contains("secret-password"));
    }

    #[test]
    #[ignore = "requires a local SFTP acceptance service and a pinned host key"]
    fn sftp_backend_roundtrips_verified_tenant_files() {
        let host = std::env::var("ZELYRA_TEST_SFTP_HOST").expect("SFTP host");
        let port = std::env::var("ZELYRA_TEST_SFTP_PORT")
            .expect("SFTP port")
            .parse()
            .expect("valid SFTP port");
        let username = std::env::var("ZELYRA_TEST_SFTP_USERNAME").expect("SFTP username");
        let password = std::env::var("ZELYRA_TEST_SFTP_PASSWORD").expect("SFTP password");
        let fingerprint =
            std::env::var("ZELYRA_TEST_SFTP_HOST_KEY_SHA256").expect("SFTP host key pin");
        let root = std::env::var("ZELYRA_TEST_SFTP_ROOT").expect("SFTP root");
        let wrong_pin_backend = SftpStorageBackend::new(SftpStorageConfig::new(
            host.clone(),
            port,
            username.clone(),
            password.clone(),
            "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            root.clone(),
        ))
        .unwrap();
        assert!(wrong_pin_backend
            .metadata_upload(77, "00000000-0000-4000-8000-000000000000", 1024)
            .is_err());
        let backend = SftpStorageBackend::new(SftpStorageConfig::new(
            host,
            port,
            username,
            password,
            fingerprint,
            root,
        ))
        .unwrap();
        assert!(backend.capabilities().listing);
        let pdf = b"%PDF-1.7\nSFTP acceptance payload\n";
        let mut reader = Cursor::new(pdf);
        let staged = backend
            .stage_upload(77, &mut reader, 1024, &["application/pdf".into()])
            .unwrap();
        let expected = staged.metadata().clone();
        let published = staged.publish().unwrap();
        assert_eq!(published, expected);
        let mut second_reader = Cursor::new(pdf);
        let second = backend
            .stage_upload(77, &mut second_reader, 1024, &["application/pdf".into()])
            .unwrap()
            .publish()
            .unwrap();
        let (_connection, sftp) = backend.connect().unwrap();
        let tenant_path = backend.tenant_path(77).unwrap();
        assert!(backend
            .runtime
            .block_on(sftp.read_dir_bounded(tenant_path, 1))
            .is_err());
        let first_page = backend.list_uploads(77, None, 1, 1024).unwrap();
        assert_eq!(first_page.files.len(), 1);
        let second_page = backend
            .list_uploads(77, first_page.next_cursor.as_deref(), 1, 1024)
            .unwrap();
        assert_eq!(second_page.files.len(), 1);
        assert!(second_page.next_cursor.is_none());
        assert_eq!(
            backend
                .metadata_upload(77, &expected.file_ref, 1024)
                .unwrap(),
            expected
        );
        let mut stream = backend
            .open_verified_upload(77, &expected.file_ref, 1024)
            .unwrap();
        let mut downloaded = Vec::new();
        std::io::Read::read_to_end(&mut stream, &mut downloaded).unwrap();
        assert_eq!(downloaded, pdf);
        assert!(backend
            .open_verified_upload(78, &expected.file_ref, 1024)
            .is_err());
        backend.remove_upload(77, &expected.file_ref).unwrap();
        backend.remove_upload(77, &second.file_ref).unwrap();
        assert!(backend
            .metadata_upload(77, &expected.file_ref, 1024)
            .is_err());
    }
}
