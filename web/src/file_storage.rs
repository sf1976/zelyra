//! Private, tenant-scoped storage primitives for validated uploads.
//!
//! This module intentionally does not decide whether a caller is authorized
//! to store or retrieve a file, nor does it coordinate a database commit.
//! Callers must validate the upload policy and commit metadata before exposing
//! the returned opaque reference.

use chrono::{DateTime, Utc};
use rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::SystemTime,
};

mod backup;
pub use backup::BackupSummary;
mod ftps;
mod legacy_ftp;
mod rclone;
mod s3;
mod sftp;
mod webdav;
pub use ftps::{FtpsStorageBackend, FtpsStorageConfig};
pub use legacy_ftp::{LegacyFtpStorageBackend, LegacyFtpStorageConfig};
pub use rclone::{RcloneStorageBackend, RcloneStorageConfig};
pub use s3::{
    S3BucketVersioningStatus, S3DefaultRetention, S3FileObjectKind, S3ObjectLockStatus,
    S3ObjectRetention, S3ObjectVersionLockStatus, S3RetentionMode, S3RetentionPeriod,
    S3StorageBackend, S3StorageConfig,
};
pub use sftp::{SftpStorageBackend, SftpStorageConfig};
pub use webdav::{WebDavStorageBackend, WebDavStorageConfig};

const MAX_UPLOAD_BYTES: u64 = 100 * 1024 * 1024;
const MAX_FILE_LIST_PAGE_SIZE: usize = 128;
const MAX_FILE_LIST_DIRECTORY_ENTRIES: usize = 10_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredFile {
    /// A random UUID-shaped identifier, not a path or client filename.
    pub file_ref: String,
    pub tenant_id: i64,
    pub media_type: &'static str,
    pub size_bytes: u64,
    pub sha256: String,
}

/// A bounded, tenant-scoped metadata page. `next_cursor` is the final
/// reference in this page when more entries are available.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileStoragePage {
    pub files: Vec<StoredFile>,
    pub next_cursor: Option<String>,
}

/// One version of a content or manifest object belonging to an S3 FileRef.
/// Delete markers are included because they hide prior retained versions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct S3FileVersion {
    pub object: S3FileObjectKind,
    pub version_id: String,
    pub last_modified: DateTime<Utc>,
    pub size_bytes: Option<u64>,
    pub is_latest: bool,
    pub is_delete_marker: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct S3FileVersionPage {
    pub versions: Vec<S3FileVersion>,
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OldUnreferencedUpload {
    pub tenant_id: i64,
    pub file_ref: String,
    pub size_bytes: u64,
    pub modified_at: SystemTime,
    pub staging_artifact: bool,
}

#[derive(Debug)]
pub struct StagedUpload {
    metadata: StoredFile,
    staging_path: Option<PathBuf>,
    metadata_staging_path: Option<PathBuf>,
    final_path: PathBuf,
    metadata_final_path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileStorageError(pub String);

impl std::fmt::Display for FileStorageError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for FileStorageError {}

/// Storage root for application-private upload blobs.
#[derive(Clone, Debug)]
pub struct FileStorage {
    root: PathBuf,
}

/// Advisory process-lifetime lock for managed upload storage. Web servers hold
/// a shared lock; destructive maintenance requires a non-blocking exclusive
/// lock. This coordinates Zelyra processes on one host, not arbitrary external
/// programs or network filesystems.
#[derive(Debug)]
pub struct StorageActivityLock {
    _file: File,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FileStorageCapabilities {
    pub metadata: bool,
    pub streaming_reads: bool,
    pub streaming_writes: bool,
    pub listing: bool,
    pub deletion: bool,
    pub versioning: bool,
    pub immutable_retention: bool,
    pub atomic_publish: bool,
}

pub trait StorageActivityGuard: std::fmt::Debug + Send + Sync {}

impl StorageActivityGuard for StorageActivityLock {}

pub trait StagedFileUpload: std::fmt::Debug + Send {
    fn metadata(&self) -> &StoredFile;
    fn publish(self: Box<Self>) -> Result<StoredFile, FileStorageError>;
}

pub trait VerifiedFileStream: Read + std::fmt::Debug + Send {
    fn metadata(&self) -> &StoredFile;
}

/// Backend-neutral operations used by upload fields and private FileRef
/// downloads. A backend instance is configured by the server; request data
/// supplies only its authenticated tenant and opaque reference.
pub trait FileStorageBackend: std::fmt::Debug + Send + Sync {
    fn capabilities(&self) -> FileStorageCapabilities;

    /// Reads validated metadata without reading the full object body. A later
    /// download must still verify the content hash before returning bytes.
    fn metadata_upload(
        &self,
        _tenant_id: i64,
        _file_ref: &str,
        _max_size_bytes: u64,
    ) -> Result<StoredFile, FileStorageError> {
        Err(FileStorageError(
            "storage backend does not support metadata lookup".into(),
        ))
    }

    /// Lists metadata in reference order. Backends must cap both page size and
    /// the work required to enumerate a tenant namespace.
    fn list_uploads(
        &self,
        _tenant_id: i64,
        _after_file_ref: Option<&str>,
        _limit: usize,
        _max_size_bytes: u64,
    ) -> Result<FileStoragePage, FileStorageError> {
        Err(FileStorageError(
            "storage backend does not support listing".into(),
        ))
    }

    /// Lists bounded, tenant-scoped provider versions for both stored objects
    /// that make up an S3 FileRef. A cursor is opaque and must be passed back
    /// unchanged to continue the same FileRef listing.
    fn list_file_versions(
        &self,
        _tenant_id: i64,
        _file_ref: &str,
        _after: Option<&str>,
        _limit: usize,
    ) -> Result<S3FileVersionPage, FileStorageError> {
        Err(FileStorageError(
            "storage backend does not support object version history".into(),
        ))
    }

    fn acquire_server_guard(
        &self,
    ) -> Result<Option<Box<dyn StorageActivityGuard>>, FileStorageError> {
        Ok(None)
    }

    fn stage_upload(
        &self,
        tenant_id: i64,
        reader: &mut dyn Read,
        max_size_bytes: u64,
        allowed_types: &[String],
    ) -> Result<Box<dyn StagedFileUpload>, FileStorageError>;

    fn open_verified_upload(
        &self,
        tenant_id: i64,
        file_ref: &str,
        max_size_bytes: u64,
    ) -> Result<Box<dyn VerifiedFileStream>, FileStorageError>;

    fn remove_upload(&self, tenant_id: i64, file_ref: &str) -> Result<(), FileStorageError>;

    /// Reads an S3-compatible provider's version ID for one tenant-scoped
    /// FileRef object. Backends without version management reject the call.
    fn current_file_object_version(
        &self,
        _tenant_id: i64,
        _file_ref: &str,
        _object: S3FileObjectKind,
    ) -> Result<String, FileStorageError> {
        Err(FileStorageError(
            "storage backend does not support object versions".into(),
        ))
    }

    /// Reads retention and Legal Hold for an exact object version. The caller
    /// must authorize and audit changes; this backend interface only enforces
    /// provider and tenant-scoped object semantics.
    fn file_object_lock_status(
        &self,
        _tenant_id: i64,
        _file_ref: &str,
        _object: S3FileObjectKind,
        _version_id: &str,
    ) -> Result<S3ObjectVersionLockStatus, FileStorageError> {
        Err(FileStorageError(
            "storage backend does not support Object Lock".into(),
        ))
    }

    fn set_file_object_retention(
        &self,
        _tenant_id: i64,
        _file_ref: &str,
        _object: S3FileObjectKind,
        _version_id: &str,
        _retention: S3ObjectRetention,
    ) -> Result<S3ObjectRetention, FileStorageError> {
        Err(FileStorageError(
            "storage backend does not support Object Lock".into(),
        ))
    }

    fn set_file_object_legal_hold(
        &self,
        _tenant_id: i64,
        _file_ref: &str,
        _object: S3FileObjectKind,
        _version_id: &str,
        _enabled: bool,
    ) -> Result<bool, FileStorageError> {
        Err(FileStorageError(
            "storage backend does not support Object Lock".into(),
        ))
    }

    /// Restores a previously verified content and manifest version pair as new
    /// current objects without deleting prior history or bypassing Object Lock.
    fn restore_file_version(
        &self,
        _tenant_id: i64,
        _file_ref: &str,
        _content_version_id: &str,
        _manifest_version_id: &str,
        _max_size_bytes: u64,
    ) -> Result<StoredFile, FileStorageError> {
        Err(FileStorageError(
            "storage backend does not support version restoration".into(),
        ))
    }
}

/// Non-secret governance metadata and live active state for a configured
/// tenant storage account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TenantStorageAccountInfo {
    pub tenant_id: i64,
    pub backend_kind: String,
    pub provider_label: Option<String>,
    pub location: Option<String>,
    pub operator: Option<String>,
    pub quota_bytes: Option<u64>,
    pub active: bool,
    pub capabilities: FileStorageCapabilities,
}

#[derive(Debug)]
struct TenantStorageEntry {
    backend: Arc<dyn FileStorageBackend>,
    info: TenantStorageAccountInfo,
    active: Arc<AtomicBool>,
}

/// Server-owned assignment of a storage backend to authenticated tenant IDs.
/// Requests never provide or override these mappings.
#[derive(Debug, Default)]
pub struct TenantStorageRegistry {
    backends: HashMap<i64, TenantStorageEntry>,
}

impl TenantStorageRegistry {
    pub fn register(
        &mut self,
        tenant_id: i64,
        backend: Arc<dyn FileStorageBackend>,
    ) -> Result<(), FileStorageError> {
        let capabilities = backend.capabilities();
        self.register_with_info(
            TenantStorageAccountInfo {
                tenant_id,
                backend_kind: "custom".into(),
                provider_label: None,
                location: None,
                operator: None,
                quota_bytes: None,
                active: true,
                capabilities,
            },
            backend,
        )
    }

    pub fn register_with_info(
        &mut self,
        info: TenantStorageAccountInfo,
        backend: Arc<dyn FileStorageBackend>,
    ) -> Result<(), FileStorageError> {
        if info.tenant_id < 0 {
            return Err(FileStorageError(
                "tenant id must be a non-negative integer".into(),
            ));
        }
        if info.quota_bytes.is_some_and(|quota| quota == 0) {
            return Err(FileStorageError(
                "tenant storage quota_bytes must be positive when configured".into(),
            ));
        }
        if self.backends.contains_key(&info.tenant_id) {
            return Err(FileStorageError(
                "tenant already has a configured storage backend".into(),
            ));
        }
        let active = Arc::new(AtomicBool::new(info.active));
        self.backends.insert(
            info.tenant_id,
            TenantStorageEntry {
                backend,
                info,
                active,
            },
        );
        Ok(())
    }

    fn backend(&self, tenant_id: i64) -> Result<Arc<dyn FileStorageBackend>, FileStorageError> {
        let entry = self
            .backends
            .get(&tenant_id)
            .ok_or_else(|| FileStorageError("tenant has no configured storage backend".into()))?;
        if !entry.active.load(Ordering::Acquire) {
            return Err(FileStorageError(
                "tenant storage account is deactivated".into(),
            ));
        }
        Ok(Arc::clone(&entry.backend))
    }

    pub fn account_info(&self, tenant_id: i64) -> Option<TenantStorageAccountInfo> {
        self.backends.get(&tenant_id).map(|entry| {
            let mut info = entry.info.clone();
            info.active = entry.active.load(Ordering::Acquire);
            info
        })
    }

    pub fn set_tenant_active(
        &self,
        tenant_id: i64,
        active: bool,
    ) -> Result<TenantStorageAccountInfo, FileStorageError> {
        let entry = self
            .backends
            .get(&tenant_id)
            .ok_or_else(|| FileStorageError("tenant has no configured storage backend".into()))?;
        entry.active.store(active, Ordering::Release);
        let mut info = entry.info.clone();
        info.active = active;
        Ok(info)
    }
}

#[derive(Clone, Debug)]
pub enum UploadStorageConfig {
    LocalRoot(PathBuf),
    Backend(Arc<dyn FileStorageBackend>),
    TenantAccounts(Arc<TenantStorageRegistry>),
}

impl UploadStorageConfig {
    /// Opens a shared backend. Tenant-account configurations must use
    /// `open_for_tenant`, so a missing authenticated tenant cannot fall back to
    /// a global storage account.
    pub fn open(&self) -> Result<Arc<dyn FileStorageBackend>, FileStorageError> {
        match self {
            Self::LocalRoot(root) => {
                let local = FileStorage::new(root)?;
                Ok(Arc::new(local))
            }
            Self::Backend(backend) => Ok(Arc::clone(backend)),
            Self::TenantAccounts(_) => Err(FileStorageError(
                "tenant-specific storage requires an authenticated tenant".into(),
            )),
        }
    }

    pub fn open_for_tenant(
        &self,
        tenant_id: i64,
    ) -> Result<Arc<dyn FileStorageBackend>, FileStorageError> {
        match self {
            Self::LocalRoot(_) | Self::Backend(_) => self.open(),
            Self::TenantAccounts(registry) => registry.backend(tenant_id),
        }
    }

    pub fn account_info_for_tenant(
        &self,
        tenant_id: i64,
    ) -> Result<TenantStorageAccountInfo, FileStorageError> {
        if tenant_id < 0 {
            return Err(FileStorageError(
                "tenant id must be a non-negative integer".into(),
            ));
        }
        match self {
            Self::LocalRoot(_) => {
                let backend = self.open()?;
                Ok(TenantStorageAccountInfo {
                    tenant_id,
                    backend_kind: "local".into(),
                    provider_label: None,
                    location: None,
                    operator: None,
                    quota_bytes: None,
                    active: true,
                    capabilities: backend.capabilities(),
                })
            }
            Self::Backend(backend) => Ok(TenantStorageAccountInfo {
                tenant_id,
                backend_kind: "backend".into(),
                provider_label: None,
                location: None,
                operator: None,
                quota_bytes: None,
                active: true,
                capabilities: backend.capabilities(),
            }),
            Self::TenantAccounts(registry) => registry
                .account_info(tenant_id)
                .ok_or_else(|| FileStorageError("tenant has no configured storage backend".into())),
        }
    }

    pub fn set_tenant_active(
        &self,
        tenant_id: i64,
        active: bool,
    ) -> Result<TenantStorageAccountInfo, FileStorageError> {
        match self {
            Self::TenantAccounts(registry) => registry.set_tenant_active(tenant_id, active),
            Self::LocalRoot(_) | Self::Backend(_) => Err(FileStorageError(
                "account activation status requires tenant_accounts storage".into(),
            )),
        }
    }

    pub fn acquire_server_guards(
        &self,
    ) -> Result<Vec<Box<dyn StorageActivityGuard>>, FileStorageError> {
        let backends = match self {
            Self::LocalRoot(_) => vec![self.open()?],
            Self::Backend(backend) => vec![Arc::clone(backend)],
            Self::TenantAccounts(registry) => registry
                .backends
                .values()
                .map(|entry| Arc::clone(&entry.backend))
                .collect(),
        };
        if backends.is_empty() {
            return Err(FileStorageError(
                "tenant storage registry has no configured backends".into(),
            ));
        }
        let mut seen = HashSet::new();
        let mut guards = Vec::new();
        for backend in backends {
            let identity = Arc::as_ptr(&backend) as *const () as usize;
            if seen.insert(identity) {
                if let Some(guard) = backend.acquire_server_guard()? {
                    guards.push(guard);
                }
            }
        }
        Ok(guards)
    }
}

#[derive(Debug)]
struct VerifiedFileBuffer {
    metadata: StoredFile,
    file: File,
}

impl Read for VerifiedFileBuffer {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.file.read(output)
    }
}

impl VerifiedFileStream for VerifiedFileBuffer {
    fn metadata(&self) -> &StoredFile {
        &self.metadata
    }
}

impl FileStorage {
    /// Creates or opens a private storage root. The configured root itself may
    /// resolve through a symlink, but generated descendants may not.
    pub fn new(root: impl AsRef<Path>) -> Result<Self, FileStorageError> {
        fs::create_dir_all(root.as_ref()).map_err(storage_error)?;
        let root = fs::canonicalize(root.as_ref()).map_err(storage_error)?;
        let metadata = fs::symlink_metadata(&root).map_err(storage_error)?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err(FileStorageError(
                "private upload storage root is not a real directory".into(),
            ));
        }
        set_private_directory_permissions(&root).map_err(storage_error)?;
        Ok(Self { root })
    }

    /// Acquires a non-blocking shared lock held by a running application
    /// server. A cleanup operation in progress prevents the server from
    /// starting against the same managed storage root.
    pub fn acquire_server_lock(&self) -> Result<StorageActivityLock, FileStorageError> {
        acquire_activity_lock(&self.root, false)
    }

    /// Acquires a non-blocking exclusive lock before destructive maintenance.
    /// It fails while any Zelyra server holds a shared lock or another
    /// maintenance operation holds the exclusive lock.
    pub fn acquire_maintenance_lock(&self) -> Result<StorageActivityLock, FileStorageError> {
        acquire_activity_lock(&self.root, true)
    }

    /// Writes validated bytes to a private staging file and returns an opaque
    /// reference. The client filename and declared MIME header are not used to
    /// derive a path or decide the detected type.
    pub fn stage(
        &self,
        tenant_id: i64,
        bytes: &[u8],
        max_size_bytes: u64,
        allowed_types: &[String],
    ) -> Result<StagedUpload, FileStorageError> {
        self.stage_reader(
            tenant_id,
            &mut Cursor::new(bytes),
            max_size_bytes,
            allowed_types,
        )
    }

    /// Streams a bounded upload into a private staging file while computing
    /// its digest. Only the short signature prefix is retained in memory.
    pub fn stage_reader(
        &self,
        tenant_id: i64,
        reader: &mut dyn Read,
        max_size_bytes: u64,
        allowed_types: &[String],
    ) -> Result<StagedUpload, FileStorageError> {
        if tenant_id < 0 {
            return Err(FileStorageError(
                "tenant id must be a non-negative integer".into(),
            ));
        }
        if max_size_bytes == 0 || max_size_bytes > MAX_UPLOAD_BYTES {
            return Err(FileStorageError(
                "upload size limit must be between 1 byte and 100 MiB".into(),
            ));
        }
        let tenant_directory = self.tenant_directory(tenant_id)?;
        let file_ref = random_uuid()?;
        let staging_path = tenant_directory.join(format!(".{file_ref}.stage"));
        let final_path = tenant_directory.join(&file_ref);
        let metadata_staging_path = tenant_directory.join(format!(".{file_ref}.meta.stage"));
        let metadata_final_path = tenant_directory.join(format!("{file_ref}.meta"));
        let mut file = create_private_file(&staging_path).map_err(storage_error)?;
        let streamed = (|| -> Result<(u64, String, Vec<u8>), FileStorageError> {
            let mut size_bytes = 0_u64;
            let mut prefix = Vec::with_capacity(8);
            let mut digest = Sha256::new();
            let mut buffer = [0_u8; 64 * 1024];
            loop {
                let count = reader.read(&mut buffer).map_err(storage_error)?;
                if count == 0 {
                    break;
                }
                size_bytes = size_bytes
                    .checked_add(count as u64)
                    .ok_or_else(|| FileStorageError("upload size is out of range".into()))?;
                if size_bytes > max_size_bytes {
                    return Err(FileStorageError(
                        "upload is empty or exceeds its declared size limit".into(),
                    ));
                }
                let prefix_count = 8_usize.saturating_sub(prefix.len()).min(count);
                prefix.extend_from_slice(&buffer[..prefix_count]);
                digest.update(&buffer[..count]);
                file.write_all(&buffer[..count]).map_err(storage_error)?;
            }
            if size_bytes == 0 {
                return Err(FileStorageError(
                    "upload is empty or exceeds its declared size limit".into(),
                ));
            }
            file.sync_all().map_err(storage_error)?;
            Ok((size_bytes, format!("{:x}", digest.finalize()), prefix))
        })();
        let (size_bytes, sha256, prefix) = match streamed {
            Ok(values) => values,
            Err(error) => {
                drop(file);
                let _ = fs::remove_file(&staging_path);
                return Err(error);
            }
        };
        let media_type = match detect_media_type(&prefix) {
            Some(media_type) => media_type,
            None => {
                drop(file);
                let _ = fs::remove_file(&staging_path);
                return Err(FileStorageError(
                    "uploaded content is not a supported PDF, PNG, or JPEG file".into(),
                ));
            }
        };
        if !allowed_types
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(media_type))
        {
            drop(file);
            let _ = fs::remove_file(&staging_path);
            return Err(FileStorageError(format!(
                "detected media type `{media_type}` is not allowed for this field"
            )));
        }
        drop(file);
        let metadata = StoredFile {
            file_ref,
            tenant_id,
            media_type,
            size_bytes,
            sha256,
        };
        let metadata_bytes = format!(
            "{}\n{}\n{}\n",
            metadata.media_type, metadata.size_bytes, metadata.sha256
        );
        let mut metadata_file = match create_private_file(&metadata_staging_path) {
            Ok(file) => file,
            Err(error) => {
                let _ = fs::remove_file(&staging_path);
                return Err(storage_error(error));
            }
        };
        if let Err(error) = metadata_file
            .write_all(metadata_bytes.as_bytes())
            .and_then(|()| metadata_file.sync_all())
        {
            drop(metadata_file);
            let _ = fs::remove_file(&staging_path);
            let _ = fs::remove_file(&metadata_staging_path);
            return Err(storage_error(error));
        }

        Ok(StagedUpload {
            metadata,
            staging_path: Some(staging_path),
            metadata_staging_path: Some(metadata_staging_path),
            final_path,
            metadata_final_path,
        })
    }

    /// Reads a tenant-owned upload by its opaque id and verifies bytes against
    /// the private manifest that was committed with the blob.
    pub fn read_verified(
        &self,
        tenant_id: i64,
        file_ref: &str,
        max_size_bytes: u64,
    ) -> Result<(StoredFile, Vec<u8>), FileStorageError> {
        let mut verified = self.open_verified_stream(tenant_id, file_ref, max_size_bytes)?;
        let metadata = verified.metadata().clone();
        let mut bytes = Vec::with_capacity(metadata.size_bytes as usize);
        verified.read_to_end(&mut bytes).map_err(storage_error)?;
        Ok((metadata, bytes))
    }

    fn open_verified_stream(
        &self,
        tenant_id: i64,
        file_ref: &str,
        max_size_bytes: u64,
    ) -> Result<VerifiedFileBuffer, FileStorageError> {
        let metadata = self.read_file_metadata(tenant_id, file_ref, max_size_bytes)?;
        let path = self.file_path(tenant_id, file_ref)?;
        let mut file = open_private_file(&path).map_err(storage_error)?;
        let mut digest = Sha256::new();
        let mut prefix = Vec::with_capacity(8);
        let mut size = 0_u64;
        let mut buffer = [0_u8; 64 * 1024];
        loop {
            let count = file.read(&mut buffer).map_err(storage_error)?;
            if count == 0 {
                break;
            }
            size = size
                .checked_add(count as u64)
                .ok_or_else(|| FileStorageError("stored file size is out of range".into()))?;
            let prefix_count = 8_usize.saturating_sub(prefix.len()).min(count);
            prefix.extend_from_slice(&buffer[..prefix_count]);
            digest.update(&buffer[..count]);
        }
        if size != metadata.size_bytes
            || !constant_time_hex_eq(&format!("{:x}", digest.finalize()), &metadata.sha256)
            || detect_media_type(&prefix) != Some(metadata.media_type)
        {
            return Err(FileStorageError(
                "stored file content does not match its manifest".into(),
            ));
        }
        file.seek(SeekFrom::Start(0)).map_err(storage_error)?;
        Ok(VerifiedFileBuffer { metadata, file })
    }

    fn list_file_metadata(
        &self,
        tenant_id: i64,
        after_file_ref: Option<&str>,
        limit: usize,
        max_size_bytes: u64,
    ) -> Result<FileStoragePage, FileStorageError> {
        if limit == 0 || limit > MAX_FILE_LIST_PAGE_SIZE {
            return Err(FileStorageError(format!(
                "file listing limit must be between 1 and {MAX_FILE_LIST_PAGE_SIZE}"
            )));
        }
        if let Some(cursor) = after_file_ref {
            if !is_canonical_uuid(cursor) {
                return Err(FileStorageError("file listing cursor is invalid".into()));
            }
        }
        if max_size_bytes == 0 || max_size_bytes > MAX_UPLOAD_BYTES {
            return Err(FileStorageError("file size limit is invalid".into()));
        }
        let tenant_directory = self.tenant_directory(tenant_id)?;
        let mut file_refs = Vec::new();
        let mut inspected = 0_usize;
        for entry in fs::read_dir(tenant_directory).map_err(storage_error)? {
            let entry = entry.map_err(storage_error)?;
            inspected += 1;
            if inspected > MAX_FILE_LIST_DIRECTORY_ENTRIES {
                return Err(FileStorageError(
                    "tenant storage namespace exceeds the bounded listing scan".into(),
                ));
            }
            let file_type = entry.file_type().map_err(storage_error)?;
            if file_type.is_symlink() || !file_type.is_file() {
                return Err(FileStorageError(
                    "tenant storage namespace contains an unsupported entry".into(),
                ));
            }
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let Some(file_ref) = name.strip_suffix(".meta") else {
                continue;
            };
            if !is_canonical_uuid(file_ref) {
                return Err(FileStorageError(
                    "tenant storage namespace contains an invalid metadata name".into(),
                ));
            }
            if after_file_ref.is_none_or(|cursor| file_ref > cursor) {
                file_refs.push(file_ref.to_owned());
            }
        }
        file_refs.sort_unstable();
        let has_more = file_refs.len() > limit;
        file_refs.truncate(limit);
        let files = file_refs
            .into_iter()
            .map(|file_ref| self.read_file_metadata(tenant_id, &file_ref, max_size_bytes))
            .collect::<Result<Vec<_>, _>>()?;
        let next_cursor = if has_more {
            files.last().map(|file| file.file_ref.clone())
        } else {
            None
        };
        Ok(FileStoragePage { files, next_cursor })
    }

    fn read_file_metadata(
        &self,
        tenant_id: i64,
        file_ref: &str,
        max_size_bytes: u64,
    ) -> Result<StoredFile, FileStorageError> {
        if max_size_bytes == 0 || max_size_bytes > MAX_UPLOAD_BYTES {
            return Err(FileStorageError("file size limit is invalid".into()));
        }
        let path = self.file_path(tenant_id, file_ref)?;
        let metadata_path = self.metadata_path(tenant_id, file_ref)?;
        let manifest_stat = fs::symlink_metadata(&metadata_path).map_err(storage_error)?;
        if manifest_stat.file_type().is_symlink()
            || !manifest_stat.is_file()
            || manifest_stat.len() > 512
        {
            return Err(FileStorageError(
                "stored file manifest is not a bounded regular file".into(),
            ));
        }
        let mut encoded = Vec::with_capacity(manifest_stat.len() as usize);
        open_private_file(&metadata_path)
            .map_err(storage_error)?
            .take(513)
            .read_to_end(&mut encoded)
            .map_err(storage_error)?;
        if encoded.len() as u64 != manifest_stat.len() || encoded.len() > 512 {
            return Err(FileStorageError("stored file manifest is invalid".into()));
        }
        let encoded = std::str::from_utf8(&encoded)
            .map_err(|_| FileStorageError("stored file manifest is invalid".into()))?;
        let mut fields = encoded.lines();
        let media_type = match fields.next().unwrap_or_default() {
            "application/pdf" => "application/pdf",
            "image/png" => "image/png",
            "image/jpeg" => "image/jpeg",
            _ => return Err(FileStorageError("stored file manifest is invalid".into())),
        };
        let size_bytes = fields
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|size| *size > 0 && *size <= max_size_bytes)
            .ok_or_else(|| FileStorageError("stored file manifest is invalid".into()))?;
        let sha256 = fields.next().unwrap_or_default();
        if fields.next().is_some() || !is_sha256_hex(sha256) {
            return Err(FileStorageError("stored file manifest is invalid".into()));
        }
        let blob_stat = fs::symlink_metadata(&path).map_err(storage_error)?;
        if blob_stat.file_type().is_symlink()
            || !blob_stat.is_file()
            || blob_stat.len() != size_bytes
            || blob_stat.len() > max_size_bytes
            || blob_stat.len() > MAX_UPLOAD_BYTES
        {
            return Err(FileStorageError(
                "stored file size or type does not match its manifest".into(),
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

    /// Reads a blob only when its reference is a canonical generated UUID and
    /// the tenant directory and file are not symlinks.
    pub fn read(
        &self,
        tenant_id: i64,
        file_ref: &str,
        expected_sha256: &str,
        max_size_bytes: u64,
    ) -> Result<Vec<u8>, FileStorageError> {
        let path = self.file_path(tenant_id, file_ref)?;
        let metadata = fs::symlink_metadata(&path).map_err(storage_error)?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(FileStorageError("stored file is not a regular file".into()));
        }
        if max_size_bytes == 0
            || metadata.len() == 0
            || metadata.len() > max_size_bytes
            || metadata.len() > MAX_UPLOAD_BYTES
        {
            return Err(FileStorageError(
                "stored file exceeds the allowed read limit".into(),
            ));
        }
        let file = open_private_file(&path).map_err(storage_error)?;
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        file.take(max_size_bytes.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(storage_error)?;
        if bytes.len() as u64 != metadata.len()
            || !constant_time_hex_eq(&sha256_hex(&bytes), expected_sha256)
        {
            return Err(FileStorageError(
                "stored file size or SHA-256 does not match its metadata".into(),
            ));
        }
        Ok(bytes)
    }

    /// Removes one generated tenant-owned reference. It never accepts a path,
    /// filename, or directory supplied by a request.
    pub fn remove(&self, tenant_id: i64, file_ref: &str) -> Result<(), FileStorageError> {
        let path = self.file_path(tenant_id, file_ref)?;
        let metadata_path = self.metadata_path(tenant_id, file_ref)?;
        let blob_exists = match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
                return Err(FileStorageError(
                    "stored file reference does not identify a regular file".into(),
                ));
            }
            Ok(_) => true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(storage_error(error)),
        };
        let manifest_exists = match fs::symlink_metadata(&metadata_path) {
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
                return Err(FileStorageError(
                    "stored file manifest is not a regular file".into(),
                ));
            }
            Ok(_) => true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(storage_error(error)),
        };

        // Remove metadata first. If unlinking the blob then fails, the
        // remaining bytes have no valid manifest and cannot be served by the
        // verified read path. Most importantly, an invalid manifest is found
        // before either entry is changed.
        if manifest_exists {
            fs::remove_file(metadata_path).map_err(storage_error)?;
        }
        if blob_exists {
            fs::remove_file(path).map_err(storage_error)?;
        }
        Ok(())
    }

    /// Finds old, well-formed managed upload pairs not referenced by the
    /// caller's current database snapshot. The caller must bound the scan and
    /// must recheck references before applying removals.
    pub fn old_unreferenced_uploads(
        &self,
        referenced: &HashSet<(i64, String)>,
        older_than: SystemTime,
        max_entries: usize,
    ) -> Result<Vec<OldUnreferencedUpload>, FileStorageError> {
        if max_entries == 0 {
            return Err(FileStorageError(
                "upload cleanup scan limit must be positive".into(),
            ));
        }
        let tenants_path = self.root.join("tenants");
        let tenants_metadata = match fs::symlink_metadata(&tenants_path) {
            Ok(metadata)
                if metadata.file_type().is_symlink()
                    || !metadata.is_dir()
                    || !tenants_path_is_contained(&self.root, &tenants_path)? =>
            {
                return Err(FileStorageError(
                    "private upload tenant root is not a contained directory".into(),
                ));
            }
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(storage_error(error)),
        };
        let _ = tenants_metadata;

        let mut scanned = 0usize;
        let mut candidates = Vec::new();
        for tenant_entry in fs::read_dir(&tenants_path).map_err(storage_error)? {
            scanned = scanned.saturating_add(1);
            if scanned > max_entries {
                return Err(FileStorageError(
                    "upload cleanup scan exceeded its entry limit".into(),
                ));
            }
            let tenant_entry = tenant_entry.map_err(storage_error)?;
            let tenant_name = tenant_entry.file_name();
            let Some(tenant_name) = tenant_name.to_str() else {
                continue;
            };
            let Ok(tenant_id) = tenant_name.parse::<i64>() else {
                continue;
            };
            if tenant_id < 0 || tenant_id.to_string() != tenant_name {
                continue;
            }
            let tenant_path = tenant_entry.path();
            let tenant_metadata = fs::symlink_metadata(&tenant_path).map_err(storage_error)?;
            if tenant_metadata.file_type().is_symlink() || !tenant_metadata.is_dir() {
                return Err(FileStorageError(
                    "private upload tenant entry is not a real directory".into(),
                ));
            }
            if !tenants_path_is_contained(&self.root, &tenant_path)? {
                return Err(FileStorageError(
                    "private upload tenant directory escapes the storage root".into(),
                ));
            }
            let mut entries = HashMap::new();
            for entry in fs::read_dir(&tenant_path).map_err(storage_error)? {
                scanned = scanned.saturating_add(1);
                if scanned > max_entries {
                    return Err(FileStorageError(
                        "upload cleanup scan exceeded its entry limit".into(),
                    ));
                }
                let entry = entry.map_err(storage_error)?;
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                let metadata = fs::symlink_metadata(entry.path()).map_err(storage_error)?;
                if metadata.file_type().is_symlink() {
                    continue;
                }
                entries.insert(name.to_owned(), metadata);
            }

            for (name, blob_metadata) in &entries {
                let (file_ref, staging_artifact, manifest_name) =
                    if let Some(file_ref) = name.strip_suffix(".stage") {
                        let Some(file_ref) = file_ref.strip_prefix('.') else {
                            continue;
                        };
                        (file_ref, true, format!(".{file_ref}.meta.stage"))
                    } else if is_canonical_uuid(name) {
                        (name.as_str(), false, format!("{name}.meta"))
                    } else {
                        continue;
                    };
                if !is_canonical_uuid(file_ref) || !blob_metadata.is_file() {
                    continue;
                }
                if !staging_artifact && referenced.contains(&(tenant_id, file_ref.to_owned())) {
                    continue;
                }
                let Some(manifest_metadata) = entries.get(&manifest_name) else {
                    continue;
                };
                if !manifest_metadata.is_file() {
                    continue;
                }
                let blob_modified = blob_metadata.modified().map_err(storage_error)?;
                let manifest_modified = manifest_metadata.modified().map_err(storage_error)?;
                let modified_at = blob_modified.max(manifest_modified);
                if modified_at >= older_than {
                    continue;
                }
                candidates.push(OldUnreferencedUpload {
                    tenant_id,
                    file_ref: file_ref.to_owned(),
                    size_bytes: blob_metadata.len(),
                    modified_at,
                    staging_artifact,
                });
            }
        }
        candidates.sort_by(|left, right| {
            (
                left.tenant_id,
                left.file_ref.as_str(),
                left.staging_artifact,
            )
                .cmp(&(
                    right.tenant_id,
                    right.file_ref.as_str(),
                    right.staging_artifact,
                ))
        });
        Ok(candidates)
    }

    /// Removes one old staging pair previously returned by
    /// `old_unreferenced_uploads`. It never accepts a path from the caller.
    pub fn remove_staging(&self, tenant_id: i64, file_ref: &str) -> Result<(), FileStorageError> {
        if tenant_id < 0 || !is_canonical_uuid(file_ref) {
            return Err(FileStorageError("invalid tenant or file reference".into()));
        }
        let tenant = self.tenant_directory(tenant_id)?;
        let blob = tenant.join(format!(".{file_ref}.stage"));
        let manifest = tenant.join(format!(".{file_ref}.meta.stage"));
        let blob_exists = regular_file_exists(&blob)?;
        let manifest_exists = regular_file_exists(&manifest)?;
        if manifest_exists {
            fs::remove_file(manifest).map_err(storage_error)?;
        }
        if blob_exists {
            fs::remove_file(blob).map_err(storage_error)?;
        }
        Ok(())
    }

    fn tenant_directory(&self, tenant_id: i64) -> Result<PathBuf, FileStorageError> {
        let tenants = self.root.join("tenants");
        ensure_private_directory(&self.root, &tenants)?;
        let tenant = tenants.join(tenant_id.to_string());
        ensure_private_directory(&self.root, &tenant)?;
        Ok(tenant)
    }

    fn file_path(&self, tenant_id: i64, file_ref: &str) -> Result<PathBuf, FileStorageError> {
        if tenant_id < 0 || !is_canonical_uuid(file_ref) {
            return Err(FileStorageError("invalid tenant or file reference".into()));
        }
        let tenant = self.tenant_directory(tenant_id)?;
        let path = tenant.join(file_ref);
        ensure_contained(&self.root, &path)?;
        Ok(path)
    }

    fn metadata_path(&self, tenant_id: i64, file_ref: &str) -> Result<PathBuf, FileStorageError> {
        let path = self.file_path(tenant_id, file_ref)?;
        Ok(path.with_file_name(format!("{file_ref}.meta")))
    }
}

impl FileStorageBackend for FileStorage {
    fn capabilities(&self) -> FileStorageCapabilities {
        FileStorageCapabilities {
            metadata: true,
            streaming_reads: true,
            streaming_writes: true,
            listing: true,
            deletion: true,
            versioning: false,
            immutable_retention: false,
            atomic_publish: true,
        }
    }

    fn metadata_upload(
        &self,
        tenant_id: i64,
        file_ref: &str,
        max_size_bytes: u64,
    ) -> Result<StoredFile, FileStorageError> {
        self.read_file_metadata(tenant_id, file_ref, max_size_bytes)
    }

    fn list_uploads(
        &self,
        tenant_id: i64,
        after_file_ref: Option<&str>,
        limit: usize,
        max_size_bytes: u64,
    ) -> Result<FileStoragePage, FileStorageError> {
        self.list_file_metadata(tenant_id, after_file_ref, limit, max_size_bytes)
    }

    fn acquire_server_guard(
        &self,
    ) -> Result<Option<Box<dyn StorageActivityGuard>>, FileStorageError> {
        self.acquire_server_lock()
            .map(|guard| Some(Box::new(guard) as Box<dyn StorageActivityGuard>))
    }

    fn stage_upload(
        &self,
        tenant_id: i64,
        reader: &mut dyn Read,
        max_size_bytes: u64,
        allowed_types: &[String],
    ) -> Result<Box<dyn StagedFileUpload>, FileStorageError> {
        self.stage_reader(tenant_id, reader, max_size_bytes, allowed_types)
            .map(|staged| Box::new(staged) as Box<dyn StagedFileUpload>)
    }

    fn open_verified_upload(
        &self,
        tenant_id: i64,
        file_ref: &str,
        max_size_bytes: u64,
    ) -> Result<Box<dyn VerifiedFileStream>, FileStorageError> {
        self.open_verified_stream(tenant_id, file_ref, max_size_bytes)
            .map(|file| Box::new(file) as Box<dyn VerifiedFileStream>)
    }

    fn remove_upload(&self, tenant_id: i64, file_ref: &str) -> Result<(), FileStorageError> {
        self.remove(tenant_id, file_ref)
    }
}

impl StagedFileUpload for StagedUpload {
    fn metadata(&self) -> &StoredFile {
        StagedUpload::metadata(self)
    }

    fn publish(self: Box<Self>) -> Result<StoredFile, FileStorageError> {
        (*self).publish()
    }
}

impl StagedUpload {
    pub fn metadata(&self) -> &StoredFile {
        &self.metadata
    }

    /// Atomically publishes the staged blob without replacing an existing
    /// file. Database callers must remove this blob if their metadata
    /// transaction fails after publication.
    pub fn publish(mut self) -> Result<StoredFile, FileStorageError> {
        let staging_path = self
            .staging_path
            .as_ref()
            .ok_or_else(|| FileStorageError("upload staging file is no longer available".into()))?;
        let metadata_staging_path = self.metadata_staging_path.as_ref().ok_or_else(|| {
            FileStorageError("upload metadata staging file is no longer available".into())
        })?;
        fs::hard_link(staging_path, &self.final_path).map_err(storage_error)?;
        if let Err(error) = fs::hard_link(metadata_staging_path, &self.metadata_final_path) {
            let _ = fs::remove_file(&self.final_path);
            return Err(storage_error(error));
        }
        if let Err(error) = fs::remove_file(staging_path) {
            let _ = fs::remove_file(&self.final_path);
            let _ = fs::remove_file(&self.metadata_final_path);
            return Err(storage_error(error));
        }
        self.staging_path = None;
        if let Err(error) = fs::remove_file(metadata_staging_path) {
            let _ = fs::remove_file(&self.final_path);
            let _ = fs::remove_file(&self.metadata_final_path);
            return Err(storage_error(error));
        }
        self.metadata_staging_path = None;
        if let Err(error) = sync_directory(
            self.final_path
                .parent()
                .expect("generated upload path has a parent"),
        ) {
            let _ = fs::remove_file(&self.final_path);
            let _ = fs::remove_file(&self.metadata_final_path);
            return Err(storage_error(error));
        }
        Ok(self.metadata.clone())
    }
}

impl Drop for StagedUpload {
    fn drop(&mut self) {
        if let Some(path) = self.staging_path.take() {
            let _ = fs::remove_file(path);
        }
        if let Some(path) = self.metadata_staging_path.take() {
            let _ = fs::remove_file(path);
        }
    }
}

fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn detect_media_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"%PDF-") {
        Some("application/pdf")
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else {
        None
    }
}

fn random_uuid() -> Result<String, FileStorageError> {
    let mut bytes = [0_u8; 16];
    OsRng
        .try_fill_bytes(&mut bytes)
        .map_err(|_| FileStorageError("operating-system random source failed".into()))?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Ok(format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    ))
}

fn is_canonical_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 36
        && [8, 13, 18, 23]
            .into_iter()
            .all(|index| bytes[index] == b'-')
        && bytes.iter().enumerate().all(|(index, byte)| {
            [8, 13, 18, 23].contains(&index)
                || byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase()
        })
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut output = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(output, "{byte:02x}");
    }
    output
}

fn constant_time_hex_eq(left: &str, right: &str) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.bytes()
        .zip(right.bytes())
        .fold(0_u8, |difference, (left, right)| {
            difference | (left ^ right)
        })
        == 0
}

fn ensure_private_directory(root: &Path, path: &Path) -> Result<(), FileStorageError> {
    if path.exists() {
        let metadata = fs::symlink_metadata(path).map_err(storage_error)?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(FileStorageError(
                "private upload path contains a symlink or non-directory".into(),
            ));
        }
    } else {
        fs::create_dir(path).map_err(storage_error)?;
    }
    ensure_contained(root, path)?;
    set_private_directory_permissions(path).map_err(storage_error)
}

fn ensure_contained(root: &Path, path: &Path) -> Result<(), FileStorageError> {
    let parent = path
        .parent()
        .ok_or_else(|| FileStorageError("private upload path has no parent".into()))?;
    let canonical_parent = fs::canonicalize(parent).map_err(storage_error)?;
    if !canonical_parent.starts_with(root) {
        return Err(FileStorageError(
            "private upload path escapes the configured storage root".into(),
        ));
    }
    Ok(())
}

fn tenants_path_is_contained(root: &Path, path: &Path) -> Result<bool, FileStorageError> {
    let canonical = fs::canonicalize(path).map_err(storage_error)?;
    Ok(canonical.starts_with(root))
}

fn regular_file_exists(path: &Path) -> Result<bool, FileStorageError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => Err(
            FileStorageError("private upload artifact is not a regular file".into()),
        ),
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(storage_error(error)),
    }
}

#[cfg(unix)]
fn set_private_directory_permissions(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn set_private_directory_permissions(_path: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "private upload storage permissions are not implemented on this platform",
    ))
}

#[cfg(unix)]
fn sync_directory(path: &Path) -> io::Result<()> {
    File::open(path)?.sync_all()
}

#[cfg(not(unix))]
fn sync_directory(_path: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "durable private upload publication is not implemented on this platform",
    ))
}

#[cfg(unix)]
fn create_private_file(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
}

#[cfg(not(unix))]
fn create_private_file(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}

#[cfg(unix)]
fn open_private_file(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
}

#[cfg(not(unix))]
fn open_private_file(path: &Path) -> io::Result<File> {
    OpenOptions::new().read(true).open(path)
}

fn storage_error(error: io::Error) -> FileStorageError {
    FileStorageError(format!("private upload storage operation failed: {error}"))
}

#[cfg(unix)]
fn acquire_activity_lock(
    root: &Path,
    exclusive: bool,
) -> Result<StorageActivityLock, FileStorageError> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};

    let path = root.join(".zelyra-upload-activity.lock");
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&path)
        .map_err(storage_error)?;
    let metadata = file.metadata().map_err(storage_error)?;
    if !metadata.is_file() || metadata.nlink() != 1 {
        return Err(FileStorageError(
            "upload activity lock is not a private regular file".into(),
        ));
    }
    file.set_permissions(fs::Permissions::from_mode(0o600))
        .map_err(storage_error)?;
    let operation = if exclusive {
        libc::LOCK_EX | libc::LOCK_NB
    } else {
        libc::LOCK_SH | libc::LOCK_NB
    };
    // SAFETY: `file` owns a valid descriptor and remains alive for the lock's
    // lifetime. flock does not retain pointers to the caller's memory.
    let result = unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(&file), operation) };
    if result != 0 {
        let error = io::Error::last_os_error();
        let message = if error.kind() == io::ErrorKind::WouldBlock {
            if exclusive {
                "managed uploads are in use by a running server or another cleanup; stop Zelyra servers and retry"
            } else {
                "managed uploads are in a maintenance window; retry starting the server"
            }
        } else {
            return Err(storage_error(error));
        };
        return Err(FileStorageError(message.into()));
    }
    Ok(StorageActivityLock { _file: file })
}

#[cfg(not(unix))]
fn acquire_activity_lock(
    _root: &Path,
    _exclusive: bool,
) -> Result<StorageActivityLock, FileStorageError> {
    Err(FileStorageError(
        "upload activity coordination is not implemented on this platform".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temporary_root() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "zelyra-private-upload-{}-{nonce}",
            std::process::id()
        ))
    }

    fn pdf_allowed() -> Vec<String> {
        vec!["application/pdf".into()]
    }

    #[cfg(unix)]
    #[test]
    fn server_and_maintenance_locks_are_mutually_exclusive() {
        let root = temporary_root();
        let storage = FileStorage::new(&root).expect("create private store");
        let server = storage.acquire_server_lock().expect("shared server lock");
        assert!(storage.acquire_maintenance_lock().is_err());
        drop(server);

        let maintenance = storage
            .acquire_maintenance_lock()
            .expect("exclusive maintenance lock");
        assert!(storage.acquire_server_lock().is_err());
        assert!(storage.acquire_maintenance_lock().is_err());
        drop(maintenance);
        storage.acquire_server_lock().expect("server can restart");
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn staged_upload_is_private_and_round_trips_with_hash_validation() {
        let root = temporary_root();
        let store = FileStorage::new(&root).expect("create private store");
        let bytes = b"%PDF-1.7\nprivate bytes";
        let staged = store
            .stage(42, bytes, 1024, &pdf_allowed())
            .expect("stage valid PDF");
        let metadata = staged.publish().expect("publish staged file");
        assert_eq!(metadata.media_type, "application/pdf");
        assert_eq!(metadata.size_bytes, bytes.len() as u64);
        let reopened = FileStorage::new(&root).expect("reopen private store");
        let (verified, verified_bytes) = reopened
            .read_verified(42, &metadata.file_ref, 1024)
            .expect("read persisted manifest and verify the blob");
        assert_eq!(verified, metadata);
        assert_eq!(verified_bytes, bytes);
        assert_eq!(
            store
                .read(42, &metadata.file_ref, &metadata.sha256, 1024)
                .unwrap(),
            bytes
        );
        assert!(store
            .read(42, &metadata.file_ref, &"0".repeat(64), 1024)
            .is_err());
        assert!(store
            .read(43, &metadata.file_ref, &metadata.sha256, 1024)
            .is_err());
        let manifest = root
            .join("tenants/42")
            .join(format!("{}.meta", metadata.file_ref));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&manifest).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        fs::write(&manifest, "application/pdf\n999\n0000000000000000000000000000000000000000000000000000000000000000\n")
            .unwrap();
        assert!(reopened
            .read_verified(42, &metadata.file_ref, 1024)
            .is_err());
        store.remove(42, &metadata.file_ref).unwrap();
        assert!(!manifest.exists());
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn reads_v196_local_file_ref_manifest_without_migration() {
        let root = temporary_root();
        let store = FileStorage::new(&root).expect("create private store");
        let file_ref = "550e8400-e29b-41d4-a716-446655440000";
        let bytes = b"%PDF-1.7\nprivate bytes";
        let sha256 = format!("{:x}", Sha256::digest(bytes));
        store.tenant_directory(42).expect("create tenant directory");
        let blob_path = store.file_path(42, file_ref).expect("build FileRef path");
        let manifest_path = store
            .metadata_path(42, file_ref)
            .expect("build manifest path");

        create_private_file(&blob_path)
            .expect("create legacy blob")
            .write_all(bytes)
            .expect("write legacy blob");
        create_private_file(&manifest_path)
            .expect("create legacy manifest")
            .write_all(format!("application/pdf\n{}\n{sha256}\n", bytes.len()).as_bytes())
            .expect("write legacy manifest");

        let (metadata, actual) = store
            .read_verified(42, file_ref, 1024)
            .expect("read the v1.9.6 FileRef without rewriting it");
        assert_eq!(metadata.file_ref, file_ref);
        assert_eq!(metadata.tenant_id, 42);
        assert_eq!(metadata.size_bytes, bytes.len() as u64);
        assert_eq!(metadata.sha256, sha256);
        assert_eq!(actual, bytes);
        assert!(store.read_verified(43, file_ref, 1024).is_err());

        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn backend_contract_keeps_tenant_bound_verified_uploads_and_capabilities() {
        let root = temporary_root();
        let local = Arc::new(FileStorage::new(&root).expect("create private store"));
        let config = UploadStorageConfig::Backend(local);
        let backend = config.open().expect("open configured backend");
        let capabilities = backend.capabilities();
        assert!(capabilities.deletion);
        assert!(capabilities.atomic_publish);
        assert!(capabilities.streaming_reads);
        assert!(capabilities.streaming_writes);
        assert!(!capabilities.immutable_retention);

        let bytes = b"%PDF-1.7\\nbackend contract";
        let mut reader = Cursor::new(bytes);
        let staged = backend
            .stage_upload(42, &mut reader, 1024, &pdf_allowed())
            .expect("stage through backend contract");
        let expected = staged.metadata().clone();
        let published = staged.publish().expect("publish through backend contract");
        assert_eq!(published, expected);

        let mut verified = backend
            .open_verified_upload(42, &expected.file_ref, 1024)
            .expect("open verified tenant file");
        assert_eq!(verified.metadata(), &expected);
        let mut actual = Vec::new();
        verified.read_to_end(&mut actual).unwrap();
        assert_eq!(actual, bytes);
        assert!(backend
            .open_verified_upload(43, &expected.file_ref, 1024)
            .is_err());

        let mut oversized = Cursor::new(b"%PDF-1.7-too-large");
        assert!(backend
            .stage_upload(42, &mut oversized, 8, &pdf_allowed())
            .is_err());
        backend
            .remove_upload(42, &expected.file_ref)
            .expect("remove through backend contract");
        assert!(backend
            .open_verified_upload(42, &expected.file_ref, 1024)
            .is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn local_backend_lists_metadata_with_bounded_tenant_cursor_pages() {
        let root = temporary_root();
        let backend = FileStorage::new(&root).expect("create private store");
        let mut expected = Vec::new();
        for bytes in [
            b"%PDF-1.7\nfirst".as_slice(),
            b"%PDF-1.7\nsecond".as_slice(),
            b"%PDF-1.7\nthird".as_slice(),
        ] {
            let mut reader = Cursor::new(bytes);
            let staged = backend
                .stage_upload(42, &mut reader, 1024, &pdf_allowed())
                .expect("stage tenant upload");
            expected.push(staged.publish().expect("publish tenant upload"));
        }
        expected.sort_by(|left, right| left.file_ref.cmp(&right.file_ref));

        let capabilities = FileStorageBackend::capabilities(&backend);
        assert!(capabilities.metadata);
        assert!(capabilities.listing);
        let first = backend
            .list_uploads(42, None, 2, 1024)
            .expect("read first metadata page");
        assert_eq!(first.files, expected[..2]);
        assert_eq!(
            first.next_cursor.as_deref(),
            Some(expected[1].file_ref.as_str())
        );

        let second = backend
            .list_uploads(42, first.next_cursor.as_deref(), 2, 1024)
            .expect("read final metadata page");
        assert_eq!(second.files, expected[2..]);
        assert_eq!(second.next_cursor, None);
        assert_eq!(
            backend
                .metadata_upload(42, &expected[0].file_ref, 1024)
                .expect("read one tenant metadata record"),
            expected[0]
        );
        let damaged_path = backend
            .file_path(42, &expected[0].file_ref)
            .expect("find tenant-owned test object");
        let mut damaged_bytes = vec![b'x'; expected[0].size_bytes as usize];
        damaged_bytes[..9].copy_from_slice(b"%PDF-1.7\n");
        fs::write(&damaged_path, damaged_bytes).expect("damage same-size test bytes");
        assert_eq!(
            backend
                .metadata_upload(42, &expected[0].file_ref, 1024)
                .expect("metadata lookup does not read object bodies"),
            expected[0]
        );
        assert!(backend
            .open_verified_upload(42, &expected[0].file_ref, 1024)
            .is_err());
        assert!(backend
            .metadata_upload(43, &expected[0].file_ref, 1024)
            .is_err());
        assert!(backend
            .list_uploads(42, Some("../foreign"), 2, 1024)
            .is_err());
        assert!(backend.list_uploads(42, None, 0, 1024).is_err());

        for file in expected {
            backend
                .remove_upload(42, &file.file_ref)
                .expect("remove listed test upload");
        }
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn tenant_storage_registry_requires_an_explicit_server_owned_assignment() {
        let first_root = temporary_root();
        let second_root = first_root.with_extension("second");
        let first: Arc<dyn FileStorageBackend> =
            Arc::new(FileStorage::new(&first_root).expect("create first store"));
        let second: Arc<dyn FileStorageBackend> =
            Arc::new(FileStorage::new(&second_root).expect("create second store"));
        let mut registry = TenantStorageRegistry::default();
        registry
            .register(7, Arc::clone(&first))
            .expect("assign first tenant backend");
        registry
            .register(8, Arc::clone(&second))
            .expect("assign second tenant backend");
        assert!(registry.register(7, Arc::clone(&second)).is_err());
        assert!(registry.register(-1, Arc::clone(&second)).is_err());

        let config = UploadStorageConfig::TenantAccounts(Arc::new(registry));
        assert!(config.open().is_err(), "there is no unscoped fallback");
        assert!(Arc::ptr_eq(
            &config.open_for_tenant(7).expect("tenant 7 backend"),
            &first
        ));
        assert!(Arc::ptr_eq(
            &config.open_for_tenant(8).expect("tenant 8 backend"),
            &second
        ));
        assert!(config.open_for_tenant(9).is_err());
        assert_eq!(config.acquire_server_guards().unwrap().len(), 2);

        let _ = fs::remove_dir_all(first_root);
        let _ = fs::remove_dir_all(second_root);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_spoofed_content_disallowed_types_and_size_overruns() {
        let root = temporary_root();
        let store = FileStorage::new(&root).unwrap();
        assert!(store.stage(1, b"not a PDF", 100, &pdf_allowed()).is_err());
        assert!(store
            .stage(1, b"%PDF-1.7", 100, &["image/png".into()])
            .is_err());
        assert!(store.stage(1, b"%PDF-1.7", 3, &pdf_allowed()).is_err());
        assert!(store.stage(-1, b"%PDF-1.7", 100, &pdf_allowed()).is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn dropping_unpublished_upload_removes_staged_bytes() {
        let root = temporary_root();
        let store = FileStorage::new(&root).unwrap();
        let staged = store.stage(1, b"%PDF-1.7", 100, &pdf_allowed()).unwrap();
        let directory = root.join("tenants/1");
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 2);
        drop(staged);
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 0);
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn failed_manifest_publication_does_not_leave_a_visible_blob() {
        use std::os::unix::fs::symlink;
        let root = temporary_root();
        let outside = temporary_root().with_extension("manifest-collision");
        fs::create_dir_all(&outside).unwrap();
        let store = FileStorage::new(&root).unwrap();
        let staged = store.stage(5, b"%PDF-1.7", 100, &pdf_allowed()).unwrap();
        let file_ref = staged.metadata().file_ref.clone();
        let directory = root.join("tenants/5");
        let manifest = directory.join(format!("{file_ref}.meta"));
        symlink(outside.join("target"), &manifest).unwrap();
        assert!(staged.publish().is_err());
        assert!(!directory.join(&file_ref).exists());
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
        fs::remove_file(manifest).unwrap();
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(outside);
    }

    #[cfg(unix)]
    #[test]
    fn refuses_to_partially_remove_blob_when_manifest_is_a_symlink() {
        use std::os::unix::fs::symlink;

        let root = temporary_root();
        let outside = temporary_root().with_extension("outside-manifest");
        fs::create_dir_all(&outside).unwrap();
        let store = FileStorage::new(&root).unwrap();
        let metadata = store
            .stage(8, b"%PDF-1.7\nprotected bytes", 1024, &pdf_allowed())
            .unwrap()
            .publish()
            .unwrap();
        let directory = root.join("tenants/8");
        let blob = directory.join(&metadata.file_ref);
        let manifest = directory.join(format!("{}.meta", metadata.file_ref));
        fs::remove_file(&manifest).unwrap();
        symlink(outside.join("target"), &manifest).unwrap();

        assert!(store.remove(8, &metadata.file_ref).is_err());
        assert!(blob.is_file(), "invalid manifest must not remove the blob");
        assert!(fs::symlink_metadata(&manifest)
            .unwrap()
            .file_type()
            .is_symlink());

        fs::remove_file(manifest).unwrap();
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(outside);
    }

    #[cfg(unix)]
    #[test]
    fn old_upload_scan_is_bounded_and_excludes_database_references() {
        let root = temporary_root();
        let store = FileStorage::new(&root).unwrap();
        let metadata = store
            .stage(9, b"%PDF-1.7\nold upload", 1024, &pdf_allowed())
            .unwrap()
            .publish()
            .unwrap();
        let referenced = HashSet::from([(9, metadata.file_ref.clone())]);
        let future_cutoff = SystemTime::now() + std::time::Duration::from_secs(60);

        assert!(store
            .old_unreferenced_uploads(&referenced, future_cutoff, 100)
            .unwrap()
            .is_empty());
        let candidates = store
            .old_unreferenced_uploads(&HashSet::new(), future_cutoff, 100)
            .unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].tenant_id, 9);
        assert_eq!(candidates[0].file_ref, metadata.file_ref);
        assert!(!candidates[0].staging_artifact);
        assert!(store
            .old_unreferenced_uploads(&HashSet::new(), future_cutoff, 1)
            .is_err());

        store.remove(9, &metadata.file_ref).unwrap();
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn old_upload_scan_finds_abandoned_staging_pairs_and_removes_them_safely() {
        let root = temporary_root();
        let store = FileStorage::new(&root).unwrap();
        let mut staged = store
            .stage(12, b"%PDF-1.7\nabandoned", 1024, &pdf_allowed())
            .unwrap();
        let file_ref = staged.metadata.file_ref.clone();
        // Simulate a process crash: prevent the Rust Drop cleanup and leave
        // the generated stage pair behind for a later maintenance scan.
        staged.staging_path.take();
        staged.metadata_staging_path.take();
        let future_cutoff = SystemTime::now() + std::time::Duration::from_secs(60);
        let candidates = store
            .old_unreferenced_uploads(&HashSet::new(), future_cutoff, 100)
            .unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].file_ref, file_ref);
        assert!(candidates[0].staging_artifact);

        store.remove_staging(12, &file_ref).unwrap();
        assert!(store
            .old_unreferenced_uploads(&HashSet::new(), future_cutoff, 100)
            .unwrap()
            .is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_tenant_directory() {
        use std::os::unix::fs::symlink;
        let root = temporary_root();
        let outside = temporary_root().with_extension("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::create_dir_all(&root).unwrap();
        symlink(&outside, root.join("tenants")).unwrap();
        let store = FileStorage::new(&root).unwrap();
        assert!(store.stage(1, b"%PDF-1.7", 100, &pdf_allowed()).is_err());
        let _ = fs::remove_file(root.join("tenants"));
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(outside);
    }

    #[cfg(not(unix))]
    #[test]
    fn refuses_storage_when_private_platform_permissions_are_unavailable() {
        let root = temporary_root();
        assert!(FileStorage::new(&root).is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn deactivated_tenant_storage_account_blocks_existing_session_immediately() {
        let root_a = temporary_root();
        let root_b = temporary_root();
        let store_a = Arc::new(FileStorage::new(&root_a).unwrap());
        let store_b = Arc::new(FileStorage::new(&root_b).unwrap());
        let mut registry = TenantStorageRegistry::default();
        registry
            .register_with_info(
                TenantStorageAccountInfo {
                    tenant_id: 11,
                    backend_kind: "local".into(),
                    provider_label: Some("local-eu".into()),
                    location: Some("de-fra".into()),
                    operator: Some("ops".into()),
                    quota_bytes: Some(1_048_576),
                    active: true,
                    capabilities: store_a.capabilities(),
                },
                store_a,
            )
            .unwrap();
        registry.register(22, store_b).unwrap();

        let config = UploadStorageConfig::TenantAccounts(Arc::new(registry));
        let opened = config.open_for_tenant(11).unwrap();
        let uploaded = opened
            .stage_upload(
                11,
                &mut Cursor::new(b"%PDF-1.7\nhello"),
                1024,
                &pdf_allowed(),
            )
            .unwrap()
            .publish()
            .unwrap();
        assert_eq!(
            config
                .account_info_for_tenant(11)
                .unwrap()
                .provider_label
                .as_deref(),
            Some("local-eu")
        );

        let deactivated = config.set_tenant_active(11, false).unwrap();
        assert!(!deactivated.active);
        assert!(config.open_for_tenant(11).is_err());
        assert!(config.open_for_tenant(22).is_ok());

        let reactivated = config.set_tenant_active(11, true).unwrap();
        assert!(reactivated.active);
        let mut stream = config
            .open_for_tenant(11)
            .unwrap()
            .open_verified_upload(11, &uploaded.file_ref, 1024)
            .unwrap();
        let mut content = Vec::new();
        stream.read_to_end(&mut content).unwrap();
        assert_eq!(content, b"%PDF-1.7\nhello");

        let _ = fs::remove_dir_all(root_a);
        let _ = fs::remove_dir_all(root_b);
    }
}
