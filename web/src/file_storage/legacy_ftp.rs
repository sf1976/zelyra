use super::{
    create_private_file, detect_media_type, is_canonical_uuid, is_sha256_hex, random_uuid,
    FileStorage, FileStorageBackend, FileStorageCapabilities, FileStorageError, StagedFileUpload,
    StoredFile, VerifiedFileStream, MAX_UPLOAD_BYTES,
};
use sha2::{Digest, Sha256};
use std::{
    fmt,
    fs::{self, File},
    io::{self, Read, Seek},
    net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs},
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::Duration,
};
use suppaftp::{types::FileType, FtpError, FtpStream};
use tokio::runtime::{Builder, Runtime};
use zeroize::Zeroize;

const LEGACY_FTP_MANIFEST_MAX_BYTES: usize = 512;
const LEGACY_FTP_TIMEOUT: Duration = Duration::from_secs(30);

/// Server-owned explicit-legacy FTP credentials and a safe tenant root.
pub struct LegacyFtpStorageConfig {
    host: String,
    port: u16,
    username: String,
    password: String,
    root: String,
    allow_insecure_transport: bool,
}

impl LegacyFtpStorageConfig {
    pub fn new(
        host: impl Into<String>,
        port: u16,
        username: impl Into<String>,
        password: impl Into<String>,
        root: impl Into<String>,
    ) -> Self {
        Self {
            host: host.into(),
            port,
            username: username.into(),
            password: password.into(),
            root: root.into(),
            allow_insecure_transport: false,
        }
    }

    pub fn with_explicit_insecure_transport(mut self) -> Self {
        self.allow_insecure_transport = true;
        self
    }
}

impl Drop for LegacyFtpStorageConfig {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}

impl fmt::Debug for LegacyFtpStorageConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LegacyFtpStorageConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &"[redacted]")
            .field("password", &"[redacted]")
            .field("root", &self.root)
            .finish()
    }
}

struct LegacyFtpConnectionConfig {
    addresses: Vec<SocketAddr>,
    username: String,
    password: String,
    root: String,
}

impl Drop for LegacyFtpConnectionConfig {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}

/// Insecure legacy FTP backend. It is only selected by an explicit operator
/// opt-in. DNS answers are pinned at construction, and passive data
/// connections must target one of the pinned server addresses.
pub struct LegacyFtpStorageBackend {
    config: Arc<LegacyFtpConnectionConfig>,
}

impl LegacyFtpStorageBackend {
    pub fn new(mut config: LegacyFtpStorageConfig) -> Result<Self, FileStorageError> {
        if config.host.trim().is_empty()
            || config.host.len() > 253
            || config.host.chars().any(char::is_control)
            || config.port == 0
            || config.username.trim().is_empty()
            || config.username.len() > 128
            || config.username.chars().any(char::is_control)
            || config.password.is_empty()
            || config.password.len() > 1024
            || !config.allow_insecure_transport
        {
            return Err(FileStorageError(
                "legacy FTP storage credentials or endpoint are invalid".into(),
            ));
        }
        let root = normalize_legacy_ftp_root(&config.root)?;
        let mut addresses = (config.host.as_str(), config.port)
            .to_socket_addrs()
            .map_err(|_| FileStorageError("legacy FTP endpoint DNS lookup failed".into()))?
            .collect::<Vec<_>>();
        addresses.sort_unstable();
        addresses.dedup();
        if addresses.is_empty()
            || addresses
                .iter()
                .any(|address| !valid_legacy_ftp_ip(address.ip()))
        {
            return Err(FileStorageError(
                "legacy FTP endpoint resolves to an address outside its network policy".into(),
            ));
        }
        let connection = Arc::new(LegacyFtpConnectionConfig {
            addresses,
            username: std::mem::take(&mut config.username),
            password: std::mem::take(&mut config.password),
            root,
        });
        Ok(Self { config: connection })
    }

    fn tenant_path(&self, tenant_id: i64) -> Result<String, FileStorageError> {
        if tenant_id < 0 {
            return Err(FileStorageError("tenant id is invalid".into()));
        }
        Ok(format!("{}/tenants/{tenant_id}", self.config.root))
    }

    fn connect(&self) -> Result<FtpStream, FileStorageError> {
        connect_legacy_ftp(&self.config)
    }

    fn read_file_metadata(
        &self,
        ftp: &mut FtpStream,
        tenant_id: i64,
        file_ref: &str,
        max_size_bytes: u64,
    ) -> Result<StoredFile, FileStorageError> {
        if !is_canonical_uuid(file_ref) || max_size_bytes == 0 || max_size_bytes > MAX_UPLOAD_BYTES
        {
            return Err(FileStorageError(
                "legacy FTP FileRef or size limit is invalid".into(),
            ));
        }
        let tenant_path = self.tenant_path(tenant_id)?;
        let manifest_path = format!("{tenant_path}/{file_ref}.meta");
        let manifest = read_remote_bounded(ftp, &manifest_path, LEGACY_FTP_MANIFEST_MAX_BYTES)?;
        let fields = std::str::from_utf8(&manifest)
            .map_err(|_| FileStorageError("stored legacy FTP manifest is invalid".into()))?
            .lines()
            .collect::<Vec<_>>();
        if fields.len() != 3 {
            return Err(FileStorageError(
                "stored legacy FTP manifest is invalid".into(),
            ));
        }
        let media_type = match fields[0] {
            "application/pdf" => "application/pdf",
            "image/png" => "image/png",
            "image/jpeg" => "image/jpeg",
            _ => {
                return Err(FileStorageError(
                    "stored legacy FTP manifest is invalid".into(),
                ))
            }
        };
        let size_bytes = fields[1]
            .parse::<u64>()
            .ok()
            .filter(|size| *size > 0 && *size <= max_size_bytes && *size <= MAX_UPLOAD_BYTES)
            .ok_or_else(|| FileStorageError("stored legacy FTP manifest is invalid".into()))?;
        if !is_sha256_hex(fields[2]) {
            return Err(FileStorageError(
                "stored legacy FTP manifest is invalid".into(),
            ));
        }
        let object_path = format!("{tenant_path}/{file_ref}");
        let object_size = ftp
            .size(&object_path)
            .map_err(|_| FileStorageError("stored legacy FTP file is unavailable".into()))?;
        if object_size as u64 != size_bytes {
            return Err(FileStorageError(
                "stored legacy FTP file size does not match its manifest".into(),
            ));
        }
        Ok(StoredFile {
            file_ref: file_ref.to_owned(),
            tenant_id,
            media_type,
            size_bytes,
            sha256: fields[2].to_owned(),
        })
    }

    fn remove_remote_if_present(&self, path: &str) {
        if let Ok(mut ftp) = self.connect() {
            let _ = ftp.rm(path);
        }
    }
}

impl fmt::Debug for LegacyFtpStorageBackend {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LegacyFtpStorageBackend")
            .field("configured", &true)
            .finish()
    }
}

fn connect_legacy_ftp(config: &LegacyFtpConnectionConfig) -> Result<FtpStream, FileStorageError> {
    for address in &config.addresses {
        let stream = match TcpStream::connect_timeout(address, LEGACY_FTP_TIMEOUT) {
            Ok(stream) => stream,
            Err(_) => continue,
        };
        stream
            .set_read_timeout(Some(LEGACY_FTP_TIMEOUT))
            .and_then(|_| stream.set_write_timeout(Some(LEGACY_FTP_TIMEOUT)))
            .map_err(|_| FileStorageError("legacy FTP socket timeout could not be set".into()))?;
        let plain = FtpStream::connect_with_stream(stream)
            .map_err(|_| FileStorageError("legacy FTP server greeting failed".into()))?;
        let addresses = config
            .addresses
            .iter()
            .map(|address| address.ip())
            .collect::<Vec<_>>();
        let mut ftp = plain.passive_stream_builder(move |passive_address| {
            if !addresses.contains(&passive_address.ip()) {
                return Err(FtpError::ConnectionError(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "legacy FTP passive address is outside the pinned endpoint",
                )));
            }
            let stream = TcpStream::connect_timeout(&passive_address, LEGACY_FTP_TIMEOUT)
                .map_err(FtpError::ConnectionError)?;
            stream
                .set_read_timeout(Some(LEGACY_FTP_TIMEOUT))
                .and_then(|_| stream.set_write_timeout(Some(LEGACY_FTP_TIMEOUT)))
                .map_err(FtpError::ConnectionError)?;
            Ok(stream)
        });
        ftp.login(&config.username, &config.password)
            .map_err(|_| FileStorageError("legacy FTP authentication failed".into()))?;
        ftp.transfer_type(FileType::Binary).map_err(|_| {
            FileStorageError("legacy FTP binary transfer mode is unavailable".into())
        })?;
        return Ok(ftp);
    }
    Err(FileStorageError(
        "legacy FTP endpoint connection failed".into(),
    ))
}

fn normalize_legacy_ftp_root(root: &str) -> Result<String, FileStorageError> {
    if !root.starts_with('/') || root.len() > 512 || root.contains('\\') {
        return Err(FileStorageError(
            "legacy FTP root must be an absolute path of safe segments".into(),
        ));
    }
    let segments = root
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>();
    if segments.iter().any(|segment| {
        *segment == "."
            || *segment == ".."
            || segment
                .bytes()
                .any(|byte| !(byte.is_ascii_alphanumeric() || b"._-".contains(&byte)))
    }) {
        return Err(FileStorageError(
            "legacy FTP root must be an absolute path of safe segments".into(),
        ));
    }
    Ok(format!("/{}", segments.join("/")))
}

fn valid_legacy_ftp_ip(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            !address.is_unspecified()
                && !address.is_multicast()
                && !address.is_link_local()
                && !address.is_broadcast()
        }
        IpAddr::V6(address) => {
            if let Some(mapped) = address.to_ipv4_mapped() {
                valid_legacy_ftp_ip(IpAddr::V4(mapped))
            } else {
                !address.is_unspecified()
                    && !address.is_multicast()
                    && !address.is_unicast_link_local()
            }
        }
    }
}

fn create_private_staging_root() -> Result<PathBuf, FileStorageError> {
    let root = std::env::temp_dir().join(format!("zelyra-legacy_ftp-{}", random_uuid()?));
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&root).map_err(|_| {
        FileStorageError("private legacy FTP staging directory could not be created".into())
    })?;
    Ok(root)
}

fn ensure_remote_directory(ftp: &mut FtpStream, path: &str) -> Result<(), FileStorageError> {
    let mut current = String::new();
    for segment in path.split('/').filter(|segment| !segment.is_empty()) {
        current.push('/');
        current.push_str(segment);
        if ftp.mkdir(&current).is_err() {
            ftp.cwd(&current).map_err(|_| {
                FileStorageError("legacy FTP tenant directory is unavailable".into())
            })?;
            ftp.cwd("/")
                .map_err(|_| FileStorageError("legacy FTP root directory is unavailable".into()))?;
        }
    }
    Ok(())
}

fn read_remote_bounded(
    ftp: &mut FtpStream,
    path: &str,
    max_bytes: usize,
) -> Result<Vec<u8>, FileStorageError> {
    ftp.retr(path, |stream| {
        let mut bytes = Vec::new();
        stream
            .take(max_bytes.saturating_add(1) as u64)
            .read_to_end(&mut bytes)
            .map_err(FtpError::ConnectionError)?;
        if bytes.len() > max_bytes {
            return Err(FtpError::BadResponse);
        }
        Ok(bytes)
    })
    .map_err(|_| FileStorageError("legacy FTP object download failed".into()))
}

struct LegacyFtpStagedUpload {
    config: Arc<LegacyFtpConnectionConfig>,
    metadata: StoredFile,
    staging_object: String,
    staging_manifest: String,
    final_object: String,
    final_manifest: String,
    local_staged: Option<super::StagedUpload>,
    local_root: Option<PathBuf>,
    remote_staging_present: bool,
}

impl fmt::Debug for LegacyFtpStagedUpload {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LegacyFtpStagedUpload")
            .field("tenant_id", &self.metadata.tenant_id)
            .field("size_bytes", &self.metadata.size_bytes)
            .finish()
    }
}

impl StagedFileUpload for LegacyFtpStagedUpload {
    fn metadata(&self) -> &StoredFile {
        &self.metadata
    }

    fn publish(mut self: Box<Self>) -> Result<StoredFile, FileStorageError> {
        let mut ftp = connect_legacy_ftp(&self.config)?;
        ftp.rename(&self.staging_object, &self.final_object)
            .map_err(|_| FileStorageError("legacy FTP file publication failed".into()))?;
        if ftp
            .rename(&self.staging_manifest, &self.final_manifest)
            .is_err()
        {
            let _ = ftp.rm(&self.final_object);
            return Err(FileStorageError(
                "legacy FTP manifest publication failed".into(),
            ));
        }
        self.remote_staging_present = false;
        self.local_staged.take();
        if let Some(root) = self.local_root.take() {
            let _ = fs::remove_dir_all(root);
        }
        Ok(self.metadata.clone())
    }
}

impl Drop for LegacyFtpStagedUpload {
    fn drop(&mut self) {
        self.local_staged.take();
        if let Some(root) = self.local_root.take() {
            let _ = fs::remove_dir_all(root);
        }
        if self.remote_staging_present {
            let config = Arc::clone(&self.config);
            let object = self.staging_object.clone();
            let manifest = self.staging_manifest.clone();
            if let Some(runtime) = legacy_ftp_cleanup_runtime() {
                runtime.spawn_blocking(move || {
                    if let Ok(mut ftp) = connect_legacy_ftp(&config) {
                        let _ = ftp.rm(object);
                        let _ = ftp.rm(manifest);
                    }
                });
            }
        }
    }
}

fn legacy_ftp_cleanup_runtime() -> Option<&'static Runtime> {
    static RUNTIME: OnceLock<Option<Runtime>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            Builder::new_multi_thread()
                .worker_threads(1)
                .max_blocking_threads(8)
                .enable_all()
                .build()
                .ok()
        })
        .as_ref()
}

struct VerifiedLegacyFtpFile {
    metadata: StoredFile,
    file: Option<File>,
    temp_path: Option<PathBuf>,
}

impl fmt::Debug for VerifiedLegacyFtpFile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("VerifiedLegacyFtpFile")
            .field("tenant_id", &self.metadata.tenant_id)
            .field("size_bytes", &self.metadata.size_bytes)
            .finish()
    }
}

impl Read for VerifiedLegacyFtpFile {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.file
            .as_mut()
            .ok_or_else(|| io::Error::other("verified legacy FTP stream is closed"))?
            .read(output)
    }
}

impl VerifiedFileStream for VerifiedLegacyFtpFile {
    fn metadata(&self) -> &StoredFile {
        &self.metadata
    }
}

impl Drop for VerifiedLegacyFtpFile {
    fn drop(&mut self) {
        self.file.take();
        if let Some(path) = self.temp_path.take() {
            let _ = fs::remove_file(path);
        }
    }
}

impl FileStorageBackend for LegacyFtpStorageBackend {
    fn capabilities(&self) -> FileStorageCapabilities {
        FileStorageCapabilities {
            metadata: true,
            streaming_reads: true,
            streaming_writes: true,
            listing: false,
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
        let mut ftp = self.connect()?;
        self.read_file_metadata(&mut ftp, tenant_id, file_ref, max_size_bytes)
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
        let tenant_path = self.tenant_path(tenant_id)?;
        let staging_dir = format!("{tenant_path}/.staging");
        let final_object = format!("{tenant_path}/{}", metadata.file_ref);
        let final_manifest = format!("{final_object}.meta");
        let staging_object = format!("{staging_dir}/{}.blob", metadata.file_ref);
        let staging_manifest = format!("{staging_dir}/{}.meta", metadata.file_ref);
        let transfer = (|| {
            let mut ftp = self.connect()?;
            ensure_remote_directory(&mut ftp, &staging_dir)?;
            let content = local_staged.staging_path.as_ref().ok_or_else(|| {
                FileStorageError("local legacy FTP staging file is unavailable".into())
            })?;
            let mut content = File::open(content).map_err(|_| {
                FileStorageError("local legacy FTP staging file is unavailable".into())
            })?;
            ftp.put_file(&staging_object, &mut content)
                .map_err(|_| FileStorageError("legacy FTP upload staging failed".into()))?;
            let manifest = local_staged.metadata_staging_path.as_ref().ok_or_else(|| {
                FileStorageError("local legacy FTP manifest is unavailable".into())
            })?;
            let mut manifest = File::open(manifest)
                .map_err(|_| FileStorageError("local legacy FTP manifest is unavailable".into()))?;
            ftp.put_file(&staging_manifest, &mut manifest)
                .map_err(|_| FileStorageError("legacy FTP manifest staging failed".into()))?;
            Ok::<_, FileStorageError>(())
        })();
        if let Err(error) = transfer {
            self.remove_remote_if_present(&staging_object);
            self.remove_remote_if_present(&staging_manifest);
            drop(local_staged);
            let _ = fs::remove_dir_all(&local_root);
            return Err(error);
        }
        Ok(Box::new(LegacyFtpStagedUpload {
            config: Arc::clone(&self.config),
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
        let mut ftp = self.connect()?;
        let metadata = self.read_file_metadata(&mut ftp, tenant_id, file_ref, max_size_bytes)?;
        let remote_path = format!("{}/{}", self.tenant_path(tenant_id)?, file_ref);
        let temp_path =
            std::env::temp_dir().join(format!("zelyra-legacy_ftp-read-{}", random_uuid()?));
        let mut spool = create_private_file(&temp_path).map_err(|_| {
            FileStorageError("verified legacy FTP download could not be staged locally".into())
        })?;
        let copied = ftp
            .retr(&remote_path, |stream| {
                let copied = io::copy(stream, &mut spool).map_err(FtpError::ConnectionError)?;
                Ok(copied)
            })
            .map_err(|_| FileStorageError("verified legacy FTP download is unavailable".into()));
        let copied = match copied {
            Ok(copied) => copied,
            Err(error) => {
                drop(spool);
                let _ = fs::remove_file(&temp_path);
                return Err(error);
            }
        };
        spool.sync_all().map_err(|_| {
            let _ = fs::remove_file(&temp_path);
            FileStorageError("verified legacy FTP download could not be synced".into())
        })?;
        if copied != metadata.size_bytes {
            drop(spool);
            let _ = fs::remove_file(&temp_path);
            return Err(FileStorageError(
                "stored legacy FTP file size is invalid".into(),
            ));
        }
        drop(spool);
        let mut file = match super::open_private_file(&temp_path) {
            Ok(file) => file,
            Err(_) => {
                let _ = fs::remove_file(&temp_path);
                return Err(FileStorageError(
                    "verified legacy FTP download could not be opened".into(),
                ));
            }
        };
        let mut digest = Sha256::new();
        let mut prefix = Vec::with_capacity(8);
        let mut buffer = [0_u8; 64 * 1024];
        loop {
            let count = file.read(&mut buffer).map_err(|_| {
                FileStorageError("verified legacy FTP download could not be read".into())
            })?;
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
                "stored legacy FTP content does not match its manifest".into(),
            ));
        }
        Ok(Box::new(VerifiedLegacyFtpFile {
            metadata,
            file: Some(file),
            temp_path: Some(temp_path),
        }))
    }

    fn remove_upload(&self, tenant_id: i64, file_ref: &str) -> Result<(), FileStorageError> {
        let mut ftp = self.connect()?;
        self.read_file_metadata(&mut ftp, tenant_id, file_ref, MAX_UPLOAD_BYTES)?;
        let tenant_path = self.tenant_path(tenant_id)?;
        ftp.rm(format!("{tenant_path}/{file_ref}.meta"))
            .map_err(|_| FileStorageError("legacy FTP manifest deletion failed".into()))?;
        ftp.rm(format!("{tenant_path}/{file_ref}"))
            .map_err(|_| FileStorageError("legacy FTP file deletion failed".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        normalize_legacy_ftp_root, valid_legacy_ftp_ip, LegacyFtpStorageBackend,
        LegacyFtpStorageConfig,
    };
    use crate::file_storage::FileStorageBackend;
    use std::{io::Cursor, net::IpAddr};

    #[test]
    fn legacy_ftp_root_and_endpoint_policy_are_fail_closed() {
        assert!(normalize_legacy_ftp_root("/zelyra/private").is_ok());
        assert!(normalize_legacy_ftp_root("relative").is_err());
        assert!(normalize_legacy_ftp_root("/zelyra/../outside").is_err());
        assert!(normalize_legacy_ftp_root("/zelyra/bad segment").is_err());
        assert!(valid_legacy_ftp_ip("127.0.0.1".parse::<IpAddr>().unwrap()));
        assert!(!valid_legacy_ftp_ip("0.0.0.0".parse::<IpAddr>().unwrap()));
        assert!(!valid_legacy_ftp_ip(
            "169.254.1.1".parse::<IpAddr>().unwrap()
        ));
        assert!(!valid_legacy_ftp_ip(
            "::ffff:169.254.1.1".parse::<IpAddr>().unwrap()
        ));
        let config = LegacyFtpStorageConfig::new(
            "ftp.example.test",
            21,
            "tenant",
            "visible-secret",
            "/zelyra",
        );
        assert!(!format!("{config:?}").contains("visible-secret"));
        assert!(LegacyFtpStorageBackend::new(config).is_err());
    }

    #[test]
    #[ignore = "requires an explicitly enabled local legacy-FTP acceptance service"]
    fn legacy_ftp_backend_roundtrips_verified_tenant_files() {
        let host = std::env::var("ZELYRA_TEST_LEGACY_FTP_HOST").expect("legacy FTP host");
        let port = std::env::var("ZELYRA_TEST_LEGACY_FTP_PORT")
            .expect("legacy FTP port")
            .parse::<u16>()
            .expect("valid legacy FTP port");
        let username =
            std::env::var("ZELYRA_TEST_LEGACY_FTP_USERNAME").expect("legacy FTP username");
        let password =
            std::env::var("ZELYRA_TEST_LEGACY_FTP_PASSWORD").expect("legacy FTP password");
        let root = std::env::var("ZELYRA_TEST_LEGACY_FTP_ROOT").expect("legacy FTP root");
        let backend = LegacyFtpStorageBackend::new(
            LegacyFtpStorageConfig::new(host, port, username, password, root)
                .with_explicit_insecure_transport(),
        )
        .unwrap();
        assert!(backend.capabilities().streaming_reads);
        assert!(backend.capabilities().streaming_writes);
        assert!(backend.capabilities().deletion);
        assert!(!backend.capabilities().listing);
        let pdf = b"%PDF-1.7\nLegacy FTP acceptance payload\n";
        let mut reader = Cursor::new(pdf);
        let staged = backend
            .stage_upload(78, &mut reader, 1024, &["application/pdf".into()])
            .unwrap();
        let expected = staged.metadata().clone();
        assert_eq!(staged.publish().unwrap(), expected);
        assert_eq!(
            backend
                .metadata_upload(78, &expected.file_ref, 1024)
                .unwrap(),
            expected
        );
        assert!(backend
            .metadata_upload(79, &expected.file_ref, 1024)
            .is_err());
        let mut stream = backend
            .open_verified_upload(78, &expected.file_ref, 1024)
            .unwrap();
        let mut downloaded = Vec::new();
        std::io::Read::read_to_end(&mut stream, &mut downloaded).unwrap();
        assert_eq!(downloaded, pdf);
        backend.remove_upload(78, &expected.file_ref).unwrap();
        assert!(backend
            .metadata_upload(78, &expected.file_ref, 1024)
            .is_err());
    }
}
