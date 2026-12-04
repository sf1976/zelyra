use super::{
    create_private_file, detect_media_type, is_canonical_uuid, is_sha256_hex, random_uuid,
    FileStorage, FileStorageBackend, FileStorageCapabilities, FileStorageError, FileStoragePage,
    StagedFileUpload, StoredFile, VerifiedFileStream, MAX_FILE_LIST_DIRECTORY_ENTRIES,
    MAX_FILE_LIST_PAGE_SIZE, MAX_UPLOAD_BYTES,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    fmt,
    fs::{self, File},
    io::{self, Read, Seek},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};
use tokio::runtime::{Builder, Runtime};

const RCLONE_TIMEOUT: Duration = Duration::from_secs(300);
const RCLONE_MANIFEST_MAX_BYTES: usize = 512;
const RCLONE_LIST_MAX_BYTES: usize = 8 * 1024 * 1024;

/// Server-owned rclone program, private config file, remote name and root.
/// The request can select neither a remote nor an object path.
pub struct RcloneStorageConfig {
    program: PathBuf,
    config_file: PathBuf,
    remote: String,
    root: String,
    process_granted: bool,
}

impl RcloneStorageConfig {
    pub fn new(
        program: impl Into<PathBuf>,
        config_file: impl Into<PathBuf>,
        remote: impl Into<String>,
        root: impl Into<String>,
    ) -> Self {
        Self {
            program: program.into(),
            config_file: config_file.into(),
            remote: remote.into(),
            root: root.into(),
            process_granted: false,
        }
    }

    pub fn with_explicit_process_grant(mut self) -> Self {
        self.process_granted = true;
        self
    }
}

impl fmt::Debug for RcloneStorageConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RcloneStorageConfig")
            .field("configured", &true)
            .finish()
    }
}

struct RcloneConnectionConfig {
    program: PathBuf,
    config_file: PathBuf,
    remote: String,
    root: String,
}

/// rclone-backed private storage. Every process receives a fixed config and
/// one validated remote namespace; arguments are passed without a shell.
pub struct RcloneStorageBackend {
    config: Arc<RcloneConnectionConfig>,
}

impl RcloneStorageBackend {
    pub fn new(config: RcloneStorageConfig) -> Result<Self, FileStorageError> {
        if !config.process_granted {
            return Err(FileStorageError(
                "rclone process execution requires an explicit operator grant".into(),
            ));
        }
        let program = canonical_rclone_program(&config.program)?;
        let config_file = validate_rclone_config_file(&config.config_file)?;
        if config.remote.is_empty()
            || config.remote.len() > 64
            || !config
                .remote
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
        {
            return Err(FileStorageError("rclone remote name is invalid".into()));
        }
        let root = normalize_rclone_root(&config.root)?;
        Ok(Self {
            config: Arc::new(RcloneConnectionConfig {
                program,
                config_file,
                remote: config.remote,
                root,
            }),
        })
    }

    fn tenant_path(&self, tenant_id: i64) -> Result<String, FileStorageError> {
        if tenant_id < 0 {
            return Err(FileStorageError("tenant id is invalid".into()));
        }
        Ok(format!("{}/tenants/{tenant_id}", self.config.root))
    }

    fn remote_path(&self, path: &str) -> String {
        format!("{}:{path}", self.config.remote)
    }

    fn run(
        &self,
        args: &[OsString],
        output_limit: Option<usize>,
    ) -> Result<Vec<u8>, FileStorageError> {
        run_rclone(&self.config, args, output_limit)
    }

    fn run_strings(
        &self,
        args: &[String],
        output_limit: Option<usize>,
    ) -> Result<Vec<u8>, FileStorageError> {
        let args = args.iter().map(OsString::from).collect::<Vec<_>>();
        self.run(&args, output_limit)
    }

    fn ensure_remote_directory(&self, path: &str) -> Result<(), FileStorageError> {
        self.run_strings(&["mkdir".into(), self.remote_path(path)], None)?;
        Ok(())
    }

    fn remote_file_size(&self, path: &str) -> Result<u64, FileStorageError> {
        let output = self.run_strings(
            &["lsjson".into(), self.remote_path(path), "--stat".into()],
            Some(64 * 1024),
        )?;
        let value: Value = serde_json::from_slice(&output)
            .map_err(|_| FileStorageError("rclone metadata response is invalid".into()))?;
        value
            .get("Size")
            .and_then(Value::as_u64)
            .ok_or_else(|| FileStorageError("rclone metadata response is invalid".into()))
    }

    fn read_manifest(&self, path: &str) -> Result<Vec<u8>, FileStorageError> {
        self.run_strings(
            &["cat".into(), self.remote_path(path)],
            Some(RCLONE_MANIFEST_MAX_BYTES),
        )
    }

    fn read_file_metadata(
        &self,
        tenant_id: i64,
        file_ref: &str,
        max_size_bytes: u64,
    ) -> Result<StoredFile, FileStorageError> {
        if !is_canonical_uuid(file_ref) || max_size_bytes == 0 || max_size_bytes > MAX_UPLOAD_BYTES
        {
            return Err(FileStorageError(
                "rclone FileRef or size limit is invalid".into(),
            ));
        }
        let tenant_path = self.tenant_path(tenant_id)?;
        let manifest_path = format!("{tenant_path}/{file_ref}.meta");
        let manifest = self.read_manifest(&manifest_path)?;
        let fields = std::str::from_utf8(&manifest)
            .map_err(|_| FileStorageError("stored rclone manifest is invalid".into()))?
            .lines()
            .collect::<Vec<_>>();
        if fields.len() != 3 {
            return Err(FileStorageError("stored rclone manifest is invalid".into()));
        }
        let media_type = match fields[0] {
            "application/pdf" => "application/pdf",
            "image/png" => "image/png",
            "image/jpeg" => "image/jpeg",
            _ => return Err(FileStorageError("stored rclone manifest is invalid".into())),
        };
        let size_bytes = fields[1]
            .parse::<u64>()
            .ok()
            .filter(|size| *size > 0 && *size <= max_size_bytes && *size <= MAX_UPLOAD_BYTES)
            .ok_or_else(|| FileStorageError("stored rclone manifest is invalid".into()))?;
        if !is_sha256_hex(fields[2]) {
            return Err(FileStorageError("stored rclone manifest is invalid".into()));
        }
        let object_path = format!("{tenant_path}/{file_ref}");
        if self.remote_file_size(&object_path)? != size_bytes {
            return Err(FileStorageError(
                "stored rclone file size does not match its manifest".into(),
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
        let _ = self.run_strings(&["deletefile".into(), self.remote_path(path)], None);
    }
}

impl fmt::Debug for RcloneStorageBackend {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RcloneStorageBackend")
            .field("configured", &true)
            .finish()
    }
}

fn canonical_rclone_program(path: &Path) -> Result<PathBuf, FileStorageError> {
    if !path.is_absolute() {
        return Err(FileStorageError(
            "rclone program must be an absolute operator-owned path".into(),
        ));
    }
    let canonical = fs::canonicalize(path)
        .map_err(|_| FileStorageError("rclone program is unavailable".into()))?;
    let metadata = fs::metadata(&canonical)
        .map_err(|_| FileStorageError("rclone program is unavailable".into()))?;
    if !metadata.is_file() {
        return Err(FileStorageError("rclone program is invalid".into()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = metadata.permissions().mode();
        if mode & 0o111 == 0 || mode & 0o022 != 0 {
            return Err(FileStorageError(
                "rclone program permissions are unsafe".into(),
            ));
        }
    }
    Ok(canonical)
}

fn validate_rclone_config_file(path: &Path) -> Result<PathBuf, FileStorageError> {
    if !path.is_absolute() {
        return Err(FileStorageError(
            "rclone config file must be an absolute path".into(),
        ));
    }
    let metadata = fs::symlink_metadata(path)
        .map_err(|_| FileStorageError("rclone config file is unavailable".into()))?;
    if !metadata.file_type().is_file() || metadata.len() > 64 * 1024 {
        return Err(FileStorageError("rclone config file is invalid".into()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(FileStorageError(
                "rclone config file permissions must be 0600 or stricter".into(),
            ));
        }
    }
    Ok(path.to_path_buf())
}

fn normalize_rclone_root(root: &str) -> Result<String, FileStorageError> {
    if root.len() > 512 || root.contains('\\') || root.starts_with('/') {
        return Err(FileStorageError(
            "rclone root must be a relative path of safe segments".into(),
        ));
    }
    let segments = root
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>();
    if segments.is_empty()
        || segments.iter().any(|segment| {
            *segment == "."
                || *segment == ".."
                || segment
                    .bytes()
                    .any(|byte| !(byte.is_ascii_alphanumeric() || b"._-".contains(&byte)))
        })
    {
        return Err(FileStorageError(
            "rclone root must be a relative path of safe segments".into(),
        ));
    }
    Ok(segments.join("/"))
}

fn run_rclone(
    config: &RcloneConnectionConfig,
    args: &[OsString],
    output_limit: Option<usize>,
) -> Result<Vec<u8>, FileStorageError> {
    let mut command = Command::new(&config.program);
    command
        .arg("--config")
        .arg(&config.config_file)
        .arg("--max-transfer")
        .arg("100M")
        .arg("--transfers")
        .arg("1")
        .arg("--checkers")
        .arg("1")
        .arg("--contimeout")
        .arg("10s")
        .arg("--timeout")
        .arg("30s")
        .arg("--retries")
        .arg("1")
        .arg("--low-level-retries")
        .arg("1")
        .args(args)
        .env_clear()
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    if output_limit.is_some() {
        command.stdout(Stdio::piped());
    } else {
        command.stdout(Stdio::null());
    }
    let mut child = command
        .spawn()
        .map_err(|_| FileStorageError("rclone operation could not start".into()))?;
    let overflow = Arc::new(AtomicBool::new(false));
    let reader = child.stdout.take().map(|mut stdout| {
        let limit = output_limit.unwrap_or(0);
        let overflow = Arc::clone(&overflow);
        thread::spawn(move || {
            let mut output = Vec::new();
            let _ = stdout
                .by_ref()
                .take(limit.saturating_add(1) as u64)
                .read_to_end(&mut output);
            if output.len() > limit {
                overflow.store(true, Ordering::Release);
            }
            output
        })
    });
    let deadline = Instant::now() + RCLONE_TIMEOUT;
    let status = loop {
        if overflow.load(Ordering::Acquire) {
            let _ = child.kill();
            let _ = child.wait();
            if let Some(reader) = reader {
                let _ = reader.join();
            }
            return Err(FileStorageError(
                "rclone response exceeds its size limit".into(),
            ));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            if let Some(reader) = reader {
                let _ = reader.join();
            }
            return Err(FileStorageError("rclone operation timed out".into()));
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(reader) = reader {
                    let _ = reader.join();
                }
                return Err(FileStorageError("rclone operation failed".into()));
            }
        }
    };
    let output = match reader {
        Some(reader) => reader
            .join()
            .map_err(|_| FileStorageError("rclone response could not be read".into()))?,
        None => Vec::new(),
    };
    if !status.success() {
        return Err(FileStorageError("rclone operation failed".into()));
    }
    Ok(output)
}

fn create_private_staging_root() -> Result<PathBuf, FileStorageError> {
    let root = std::env::temp_dir().join(format!("zelyra-rclone-{}", random_uuid()?));
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&root).map_err(|_| {
        FileStorageError("private rclone staging directory could not be created".into())
    })?;
    Ok(root)
}

struct RcloneStagedUpload {
    config: Arc<RcloneConnectionConfig>,
    metadata: StoredFile,
    staging_object: String,
    staging_manifest: String,
    final_object: String,
    final_manifest: String,
    local_staged: Option<super::StagedUpload>,
    local_root: Option<PathBuf>,
    remote_staging_present: bool,
}

impl fmt::Debug for RcloneStagedUpload {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RcloneStagedUpload")
            .field("tenant_id", &self.metadata.tenant_id)
            .field("size_bytes", &self.metadata.size_bytes)
            .finish()
    }
}

impl StagedFileUpload for RcloneStagedUpload {
    fn metadata(&self) -> &StoredFile {
        &self.metadata
    }

    fn publish(mut self: Box<Self>) -> Result<StoredFile, FileStorageError> {
        let runner = RcloneRunner(Arc::clone(&self.config));
        runner.move_remote(&self.staging_object, &self.final_object)?;
        if runner
            .move_remote(&self.staging_manifest, &self.final_manifest)
            .is_err()
        {
            runner.delete_remote(&self.final_object);
            return Err(FileStorageError(
                "rclone manifest publication failed".into(),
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

struct RcloneRunner(Arc<RcloneConnectionConfig>);

impl RcloneRunner {
    fn run(
        &self,
        args: &[String],
        output_limit: Option<usize>,
    ) -> Result<Vec<u8>, FileStorageError> {
        let args = args.iter().map(OsString::from).collect::<Vec<_>>();
        run_rclone(&self.0, &args, output_limit)
    }

    fn delete_remote(&self, path: &str) {
        let remote = format!("{}:{path}", self.0.remote);
        let _ = self.run(&["deletefile".into(), remote], None);
    }

    fn move_remote(&self, from: &str, to: &str) -> Result<(), FileStorageError> {
        self.run(
            &[
                "moveto".into(),
                format!("{}:{from}", self.0.remote),
                format!("{}:{to}", self.0.remote),
            ],
            None,
        )?;
        Ok(())
    }
}

impl Drop for RcloneStagedUpload {
    fn drop(&mut self) {
        self.local_staged.take();
        if let Some(root) = self.local_root.take() {
            let _ = fs::remove_dir_all(root);
        }
        if self.remote_staging_present {
            let config = Arc::clone(&self.config);
            let object = self.staging_object.clone();
            let manifest = self.staging_manifest.clone();
            if let Some(runtime) = rclone_cleanup_runtime() {
                runtime.spawn_blocking(move || {
                    let runner = RcloneRunner(config);
                    runner.delete_remote(&object);
                    runner.delete_remote(&manifest);
                });
            }
        }
    }
}

fn rclone_cleanup_runtime() -> Option<&'static Runtime> {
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

struct VerifiedRcloneFile {
    metadata: StoredFile,
    file: Option<File>,
    temp_path: Option<PathBuf>,
}

impl fmt::Debug for VerifiedRcloneFile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("VerifiedRcloneFile")
            .field("tenant_id", &self.metadata.tenant_id)
            .field("size_bytes", &self.metadata.size_bytes)
            .finish()
    }
}

impl Read for VerifiedRcloneFile {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.file
            .as_mut()
            .ok_or_else(|| io::Error::other("verified rclone stream is closed"))?
            .read(output)
    }
}

impl VerifiedFileStream for VerifiedRcloneFile {
    fn metadata(&self) -> &StoredFile {
        &self.metadata
    }
}

impl Drop for VerifiedRcloneFile {
    fn drop(&mut self) {
        self.file.take();
        if let Some(path) = self.temp_path.take() {
            let _ = fs::remove_file(path);
        }
    }
}

impl FileStorageBackend for RcloneStorageBackend {
    fn capabilities(&self) -> FileStorageCapabilities {
        FileStorageCapabilities {
            metadata: true,
            streaming_reads: true,
            streaming_writes: true,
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
        self.read_file_metadata(tenant_id, file_ref, max_size_bytes)
    }

    fn list_uploads(
        &self,
        tenant_id: i64,
        after_file_ref: Option<&str>,
        limit: usize,
        max_size_bytes: u64,
    ) -> Result<FileStoragePage, FileStorageError> {
        let limit = limit.clamp(1, MAX_FILE_LIST_PAGE_SIZE);
        if max_size_bytes == 0 || max_size_bytes > MAX_UPLOAD_BYTES {
            return Err(FileStorageError("rclone size limit is invalid".into()));
        }
        if let Some(cursor) = after_file_ref {
            if !is_canonical_uuid(cursor) {
                return Err(FileStorageError("rclone listing cursor is invalid".into()));
            }
        }
        let tenant_path = self.tenant_path(tenant_id)?;
        self.ensure_remote_directory(&tenant_path)?;
        let output = self.run_strings(
            &[
                "lsjson".into(),
                self.remote_path(&tenant_path),
                "--max-depth".into(),
                "1".into(),
                "--files-only".into(),
            ],
            Some(RCLONE_LIST_MAX_BYTES),
        )?;
        let entries: Vec<Value> = serde_json::from_slice(&output)
            .map_err(|_| FileStorageError("rclone listing response is invalid".into()))?;
        if entries.len() > MAX_FILE_LIST_DIRECTORY_ENTRIES * 2 {
            return Err(FileStorageError(
                "rclone listing exceeds its work limit".into(),
            ));
        }
        let mut ids = entries
            .iter()
            .filter_map(|entry| {
                let name = entry.get("Name")?.as_str()?;
                let file_ref = name.strip_suffix(".meta")?;
                is_canonical_uuid(file_ref).then(|| file_ref.to_owned())
            })
            .collect::<Vec<_>>();
        ids.sort();
        ids.dedup();
        if ids.len() > MAX_FILE_LIST_DIRECTORY_ENTRIES {
            return Err(FileStorageError(
                "rclone listing exceeds its work limit".into(),
            ));
        }
        let after = after_file_ref.unwrap_or_default();
        let mut selected = ids
            .into_iter()
            .filter(|file_ref| file_ref.as_str() > after)
            .take(limit + 1)
            .collect::<Vec<_>>();
        let has_more = selected.len() > limit;
        if has_more {
            selected.pop();
        }
        let next_cursor = if has_more {
            selected.last().cloned()
        } else {
            None
        };
        let mut files = Vec::with_capacity(selected.len());
        for file_ref in selected {
            files.push(self.read_file_metadata(tenant_id, &file_ref, max_size_bytes)?);
        }
        Ok(FileStoragePage { files, next_cursor })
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
            self.ensure_remote_directory(&staging_dir)?;
            let content = local_staged.staging_path.as_ref().ok_or_else(|| {
                FileStorageError("local rclone staging file is unavailable".into())
            })?;
            self.run_strings(
                &[
                    "copyto".into(),
                    content.to_string_lossy().into_owned(),
                    self.remote_path(&staging_object),
                ],
                None,
            )?;
            let manifest = local_staged
                .metadata_staging_path
                .as_ref()
                .ok_or_else(|| FileStorageError("local rclone manifest is unavailable".into()))?;
            self.run_strings(
                &[
                    "copyto".into(),
                    manifest.to_string_lossy().into_owned(),
                    self.remote_path(&staging_manifest),
                ],
                None,
            )?;
            Ok::<_, FileStorageError>(())
        })();
        if let Err(error) = transfer {
            self.remove_remote_if_present(&staging_object);
            self.remove_remote_if_present(&staging_manifest);
            drop(local_staged);
            let _ = fs::remove_dir_all(&local_root);
            return Err(error);
        }
        Ok(Box::new(RcloneStagedUpload {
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
        let metadata = self.read_file_metadata(tenant_id, file_ref, max_size_bytes)?;
        let remote_path = format!("{}/{file_ref}", self.tenant_path(tenant_id)?);
        let temp_path = std::env::temp_dir().join(format!("zelyra-rclone-read-{}", random_uuid()?));
        create_private_file(&temp_path).map_err(|_| {
            FileStorageError("verified rclone download could not be staged locally".into())
        })?;
        let copied = self.run_strings(
            &[
                "copyto".into(),
                self.remote_path(&remote_path),
                temp_path.to_string_lossy().into_owned(),
            ],
            None,
        );
        if let Err(error) = copied {
            let _ = fs::remove_file(&temp_path);
            return Err(error);
        }
        let mut file = match super::open_private_file(&temp_path) {
            Ok(file) => file,
            Err(_) => {
                let _ = fs::remove_file(&temp_path);
                return Err(FileStorageError(
                    "verified rclone download could not be opened".into(),
                ));
            }
        };
        if file.metadata().map(|metadata| metadata.len()).ok() != Some(metadata.size_bytes) {
            drop(file);
            let _ = fs::remove_file(&temp_path);
            return Err(FileStorageError(
                "stored rclone file size is invalid".into(),
            ));
        }
        let mut digest = Sha256::new();
        let mut prefix = Vec::with_capacity(8);
        let mut buffer = [0_u8; 64 * 1024];
        loop {
            let count = file.read(&mut buffer).map_err(|_| {
                FileStorageError("verified rclone download could not be read".into())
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
                "stored rclone content does not match its manifest".into(),
            ));
        }
        Ok(Box::new(VerifiedRcloneFile {
            metadata,
            file: Some(file),
            temp_path: Some(temp_path),
        }))
    }

    fn remove_upload(&self, tenant_id: i64, file_ref: &str) -> Result<(), FileStorageError> {
        self.read_file_metadata(tenant_id, file_ref, MAX_UPLOAD_BYTES)?;
        let tenant_path = self.tenant_path(tenant_id)?;
        self.run_strings(
            &[
                "deletefile".into(),
                self.remote_path(&format!("{tenant_path}/{file_ref}.meta")),
            ],
            None,
        )?;
        self.run_strings(
            &[
                "deletefile".into(),
                self.remote_path(&format!("{tenant_path}/{file_ref}")),
            ],
            None,
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{normalize_rclone_root, RcloneStorageBackend, RcloneStorageConfig};
    use crate::file_storage::FileStorageBackend;
    use std::path::PathBuf;

    #[test]
    fn rclone_remote_paths_and_private_config_fail_closed() {
        assert_eq!(
            normalize_rclone_root("zelyra/private").unwrap(),
            "zelyra/private"
        );
        assert!(normalize_rclone_root("../outside").is_err());
        assert!(normalize_rclone_root("/absolute").is_err());
        assert!(normalize_rclone_root("bad segment").is_err());
        let process_grant_required = RcloneStorageBackend::new(RcloneStorageConfig::new(
            "rclone",
            "/missing/rclone.conf",
            "remote",
            "zelyra",
        ))
        .unwrap_err();
        assert!(process_grant_required
            .to_string()
            .contains("explicit operator grant"));
    }

    #[test]
    #[ignore = "requires a local rclone WebDAV service and explicit operator-owned config"]
    fn rclone_backend_roundtrips_verified_tenant_files() {
        let program = std::env::var_os("ZELYRA_TEST_RCLONE_PROGRAM").expect("rclone program");
        let config = std::env::var_os("ZELYRA_TEST_RCLONE_CONFIG").expect("rclone config");
        let remote = std::env::var("ZELYRA_TEST_RCLONE_REMOTE").expect("rclone remote");
        let root = std::env::var("ZELYRA_TEST_RCLONE_ROOT").expect("rclone root");
        let backend = RcloneStorageBackend::new(
            RcloneStorageConfig::new(PathBuf::from(program), PathBuf::from(config), remote, root)
                .with_explicit_process_grant(),
        )
        .unwrap();
        assert!(backend.capabilities().listing);
        assert!(!backend.capabilities().versioning);
        let pdf = b"%PDF-1.7\nrclone acceptance payload\n";
        let mut reader = std::io::Cursor::new(pdf);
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
        let page = backend.list_uploads(78, None, 10, 1024).unwrap();
        assert_eq!(page.files, vec![expected.clone()]);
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
