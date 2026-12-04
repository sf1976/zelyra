use super::{
    create_private_file, detect_media_type, is_canonical_uuid, is_sha256_hex, open_private_file,
    random_uuid, FileStorageBackend, FileStorageCapabilities, FileStorageError, S3FileVersion,
    S3FileVersionPage, StagedFileUpload, StoredFile, VerifiedFileStream, MAX_UPLOAD_BYTES,
};
use base64::{
    engine::general_purpose::{STANDARD as BASE64, URL_SAFE_NO_PAD},
    Engine as _,
};
use chrono::{DateTime, SecondsFormat, Utc};
use futures_util::TryStreamExt;
use md5::{Digest as _, Md5};
use object_store::{
    aws::{AmazonS3, AmazonS3Builder, AwsCredential, AwsCredentialProvider},
    client::{
        Certificate, ClientOptions, DnsError, DnsFuture, DnsResolver, StaticCredentialProvider,
    },
    path::Path as ObjectPath,
    signer::{HeaderName, HeaderValue, Method, SignedUrlOptions, Signer},
    GetOptions, MultipartUpload, ObjectStore, ObjectStoreExt, PutMultipartOptions,
};
use quick_xml::{events::Event, Reader as XmlReader};
use sha2::{Digest, Sha256};
use std::{
    fmt,
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
    net::{IpAddr, SocketAddr, ToSocketAddrs},
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::runtime::Runtime;
use url::Url;
use zeroize::Zeroize;

const S3_PART_SIZE: usize = 8 * 1024 * 1024;
const S3_MANIFEST_MAX_BYTES: u64 = 512;
const S3_BUCKET_CONFIG_RESPONSE_MAX_BYTES: usize = 16 * 1024;
const S3_VERSION_LIST_RESPONSE_MAX_BYTES: usize = 1024 * 1024;
const S3_VERSION_LIST_MAX_PAGE_SIZE: usize = 128;

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct S3VersionListCursor {
    prefix: String,
    key_marker: String,
    version_id_marker: String,
}

#[derive(serde::Deserialize)]
struct S3VersionListXml {
    #[serde(rename = "$value", default)]
    entries: Vec<S3VersionListXmlEntry>,
}

#[derive(serde::Deserialize)]
enum S3VersionListXmlEntry {
    #[serde(rename = "Name")]
    Name(String),
    #[serde(rename = "Prefix")]
    Prefix(String),
    #[serde(rename = "KeyMarker")]
    KeyMarker(String),
    #[serde(rename = "VersionIdMarker")]
    VersionIdMarker(String),
    #[serde(rename = "Version")]
    Version(S3VersionXmlEntry),
    #[serde(rename = "DeleteMarker")]
    DeleteMarker(S3VersionXmlEntry),
    #[serde(rename = "IsTruncated")]
    IsTruncated(bool),
    #[serde(rename = "NextKeyMarker")]
    NextKeyMarker(String),
    #[serde(rename = "NextVersionIdMarker")]
    NextVersionIdMarker(String),
    #[serde(rename = "MaxKeys")]
    MaxKeys(usize),
}

#[derive(serde::Deserialize)]
struct S3VersionXmlEntry {
    #[serde(rename = "Key")]
    key: String,
    #[serde(rename = "VersionId")]
    version_id: String,
    #[serde(rename = "LastModified")]
    last_modified: String,
    #[serde(rename = "Size", default)]
    size_bytes: Option<u64>,
    #[serde(rename = "IsLatest")]
    is_latest: bool,
}

/// Read-only status returned by S3's GetBucketVersioning operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum S3BucketVersioningStatus {
    /// Versioning has never been enabled for this bucket.
    Unversioned,
    Enabled,
    Suspended,
}

/// Read-only status returned by S3's GetObjectLockConfiguration operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum S3ObjectLockStatus {
    /// The provider confirmed that this bucket has no Object Lock configuration.
    NotEnabled,
    /// The provider returned the active bucket configuration.
    Enabled {
        /// Default retention applied to new objects, if configured.
        default_retention: Option<S3DefaultRetention>,
    },
    /// The endpoint explicitly reports that this operation is unsupported.
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct S3DefaultRetention {
    /// Retention mode enforced for matching object versions.
    pub mode: S3RetentionMode,
    /// Configured retention period.
    pub period: S3RetentionPeriod,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum S3RetentionMode {
    /// Retention can be bypassed only with the provider's explicit bypass permission.
    Governance,
    /// Retention cannot be bypassed during its protected period.
    Compliance,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum S3RetentionPeriod {
    /// Retain for a number of days.
    Days(u32),
    /// Retain for a number of years.
    Years(u32),
}

/// The two opaque objects that make up a private S3 FileRef.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum S3FileObjectKind {
    Content,
    Manifest,
}

/// Retention confirmed by the S3 provider for one exact object version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct S3ObjectRetention {
    pub mode: S3RetentionMode,
    pub retain_until: DateTime<Utc>,
}

impl S3ObjectRetention {
    /// Validates that applying this request cannot shorten an existing lock or
    /// weaken Compliance mode. Provider writes still verify this transition
    /// immediately before mutation.
    pub fn validate_extension_of(&self, current: Option<&Self>) -> Result<(), FileStorageError> {
        validate_retention_transition(current, self)
    }
}

/// Object Lock state read back from one exact S3 object version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct S3ObjectVersionLockStatus {
    pub version_id: String,
    pub retention: Option<S3ObjectRetention>,
    pub legal_hold: bool,
}

/// Server-side S3 credentials and endpoint configuration. HTTP is allowed only
/// for a loopback endpoint explicitly marked for local development/testing.
pub struct S3StorageConfig {
    endpoint: String,
    region: String,
    bucket: String,
    access_key_id: String,
    secret_access_key: String,
    prefix: String,
    allow_private_endpoint: bool,
    allow_local_http: bool,
    root_certificate_pem: Option<String>,
}

impl S3StorageConfig {
    pub fn new(
        endpoint: impl Into<String>,
        region: impl Into<String>,
        bucket: impl Into<String>,
        access_key_id: impl Into<String>,
        secret_access_key: impl Into<String>,
    ) -> Self {
        Self {
            endpoint: endpoint.into(),
            region: region.into(),
            bucket: bucket.into(),
            access_key_id: access_key_id.into(),
            secret_access_key: secret_access_key.into(),
            prefix: "zelyra".into(),
            allow_private_endpoint: false,
            allow_local_http: false,
            root_certificate_pem: None,
        }
    }

    /// Allows endpoints whose complete DNS answer set is private or loopback.
    /// Link-local, unspecified and multicast addresses remain rejected.
    pub fn with_private_endpoint_access(mut self, enabled: bool) -> Self {
        self.allow_private_endpoint = enabled;
        self
    }

    /// Permits plain HTTP only when every resolved endpoint address is
    /// loopback. This is intended for local development and test services.
    pub fn with_local_http(mut self, enabled: bool) -> Self {
        self.allow_local_http = enabled;
        self
    }

    /// Adds a private CA certificate while keeping normal certificate and
    /// hostname verification enabled.
    pub fn with_root_certificate_pem(mut self, pem: impl Into<String>) -> Self {
        self.root_certificate_pem = Some(pem.into());
        self
    }

    /// Sets the opaque key prefix used inside the configured bucket.
    pub fn with_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.prefix = prefix.into();
        self
    }
}

impl fmt::Debug for S3StorageConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("S3StorageConfig")
            .field("endpoint", &"[configured]")
            .field("region", &self.region)
            .field("bucket", &self.bucket)
            .field("credentials", &"[REDACTED]")
            .field("prefix", &self.prefix)
            .field("allow_private_endpoint", &self.allow_private_endpoint)
            .field("allow_local_http", &self.allow_local_http)
            .finish()
    }
}

impl Drop for S3StorageConfig {
    fn drop(&mut self) {
        self.access_key_id.zeroize();
        self.secret_access_key.zeroize();
    }
}

#[derive(Clone)]
struct PinnedEndpointResolver {
    host: String,
    addresses: Vec<IpAddr>,
}

impl fmt::Debug for PinnedEndpointResolver {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PinnedEndpointResolver")
            .field("host", &"[configured]")
            .field("address_count", &self.addresses.len())
            .finish()
    }
}

impl DnsResolver for PinnedEndpointResolver {
    fn resolve(&self, host: &str) -> DnsFuture {
        let expected_host = self.host.clone();
        let requested_host = host.to_owned();
        let addresses = self.addresses.clone();
        Box::pin(async move {
            if requested_host.eq_ignore_ascii_case(&expected_host) {
                Ok(addresses)
            } else {
                Err(Box::new(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "storage endpoint host is not configured",
                )) as DnsError)
            }
        })
    }
}

pub struct S3StorageBackend {
    store: Arc<dyn ObjectStore>,
    signer: Arc<AmazonS3>,
    management_client: reqwest::Client,
    endpoint_host: String,
    endpoint_port: u16,
    allow_http: bool,
    runtime: Arc<Runtime>,
    prefix: String,
}

impl fmt::Debug for S3StorageBackend {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("S3StorageBackend")
            .field("configured", &true)
            .field("prefix", &self.prefix)
            .finish()
    }
}

impl S3StorageBackend {
    pub fn new(mut config: S3StorageConfig) -> Result<Self, FileStorageError> {
        if config.region.is_empty()
            || !config
                .region
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            || !valid_bucket_name(&config.bucket)
            || config.access_key_id.is_empty()
            || config.secret_access_key.is_empty()
        {
            return Err(FileStorageError(
                "S3 storage configuration is incomplete or invalid".into(),
            ));
        }
        let prefix = validate_prefix(&config.prefix)?;
        if config
            .root_certificate_pem
            .as_ref()
            .is_some_and(|pem| pem.len() > 64 * 1024)
        {
            return Err(FileStorageError(
                "S3 root certificate exceeds its size limit".into(),
            ));
        }
        let endpoint = Url::parse(&config.endpoint)
            .map_err(|_| FileStorageError("S3 endpoint URL is invalid".into()))?;
        if !endpoint.username().is_empty()
            || endpoint.password().is_some()
            || endpoint.query().is_some()
            || endpoint.fragment().is_some()
            || endpoint.path() != "/"
        {
            return Err(FileStorageError(
                "S3 endpoint must not contain credentials, paths, query, or fragment".into(),
            ));
        }
        let host = endpoint
            .host_str()
            .ok_or_else(|| FileStorageError("S3 endpoint must include a host".into()))?
            .to_owned();
        let allow_http = if endpoint.scheme() == "https" {
            false
        } else if endpoint.scheme() == "http" && config.allow_local_http {
            true
        } else {
            return Err(FileStorageError(
                "S3 endpoint must use HTTPS (local HTTP requires explicit loopback mode)".into(),
            ));
        };
        let port = endpoint
            .port_or_known_default()
            .ok_or_else(|| FileStorageError("S3 endpoint port is invalid".into()))?;
        let addresses = resolve_endpoint(&host, port)?;
        if addresses.is_empty()
            || addresses.iter().any(|address| {
                if allow_http {
                    !address.is_loopback()
                } else if config.allow_private_endpoint {
                    !is_public_or_allowed_private(*address)
                } else {
                    !zelyra_runtime::is_public_ip(*address)
                }
            })
        {
            return Err(FileStorageError(
                "S3 endpoint resolves to an address outside its configured network policy".into(),
            ));
        }
        let proxy_exclusion = host.clone();
        let endpoint_host = host.clone();
        let endpoint_addresses = addresses
            .iter()
            .map(|address| SocketAddr::new(*address, port))
            .collect::<Vec<_>>();
        let resolver = Arc::new(PinnedEndpointResolver { host, addresses });
        let mut client_options = ClientOptions::new()
            .with_allow_http(allow_http)
            .with_timeout(Duration::from_secs(120))
            .with_connect_timeout(Duration::from_secs(5))
            .with_read_timeout(Duration::from_secs(30))
            .with_dns_resolver(resolver)
            // An explicit proxy disables reqwest's environment proxy discovery;
            // exclude the sole pinned endpoint so its credentials go directly.
            .with_proxy_url("http://127.0.0.1:9")
            .with_proxy_excludes(proxy_exclusion);
        if let Some(pem) = &config.root_certificate_pem {
            let certificate = Certificate::from_pem(pem.as_bytes())
                .map_err(|_| FileStorageError("S3 root certificate is invalid".into()))?;
            client_options = client_options.with_root_certificate(certificate);
        }
        if !allow_http {
            ensure_ring_crypto_provider();
        }
        let management_client = build_s3_management_client(
            &endpoint_host,
            &endpoint_addresses,
            config.root_certificate_pem.as_deref(),
        )?;
        let credential: AwsCredentialProvider =
            Arc::new(StaticCredentialProvider::new(AwsCredential {
                key_id: std::mem::take(&mut config.access_key_id),
                secret_key: std::mem::take(&mut config.secret_access_key),
                token: None,
            }));
        let signer = Arc::new(
            AmazonS3Builder::new()
                .with_region(config.region.clone())
                .with_bucket_name(config.bucket.clone())
                .with_credentials(credential)
                .with_endpoint(config.endpoint.clone())
                .with_virtual_hosted_style_request(false)
                .with_allow_http(allow_http)
                .with_client_options(client_options)
                .build()
                .map_err(|_| {
                    FileStorageError("S3 backend configuration could not be built".into())
                })?,
        );
        let runtime = shared_runtime()?;
        let store: Arc<dyn ObjectStore> = signer.clone();
        Ok(Self {
            store,
            signer,
            management_client,
            endpoint_host,
            endpoint_port: port,
            allow_http,
            runtime,
            prefix,
        })
    }

    /// Reads the bucket's versioning state. This makes one signed, read-only
    /// S3 management request and never changes bucket configuration.
    pub fn bucket_versioning_status(&self) -> Result<S3BucketVersioningStatus, FileStorageError> {
        let (status, body) = self.get_bucket_configuration("versioning")?;
        if status != 200 {
            return Err(FileStorageError(
                "S3 bucket versioning status is unavailable".into(),
            ));
        }
        parse_s3_bucket_versioning_status(&body)
    }

    /// Reads the bucket's Object Lock configuration without changing it.
    pub fn bucket_object_lock_status(&self) -> Result<S3ObjectLockStatus, FileStorageError> {
        let (status, body) = self.get_bucket_configuration("object-lock")?;
        parse_s3_object_lock_response(status, &body)
    }

    /// Lists the provider's content and manifest versions for one FileRef.
    /// The signed request is restricted to that tenant-owned key prefix, and
    /// the provider response is checked against the exact two FileRef keys.
    pub fn list_file_versions(
        &self,
        tenant_id: i64,
        file_ref: &str,
        after: Option<&str>,
        limit: usize,
    ) -> Result<S3FileVersionPage, FileStorageError> {
        if !(1..=S3_VERSION_LIST_MAX_PAGE_SIZE).contains(&limit) {
            return Err(FileStorageError(format!(
                "S3 version listing limit must be between 1 and {S3_VERSION_LIST_MAX_PAGE_SIZE}"
            )));
        }
        let content_path = self.file_object_path(tenant_id, file_ref, S3FileObjectKind::Content)?;
        let manifest_path =
            self.file_object_path(tenant_id, file_ref, S3FileObjectKind::Manifest)?;
        let content_key = content_path.as_ref().to_owned();
        let manifest_key = manifest_path.as_ref().to_owned();
        let cursor = after
            .map(|cursor| {
                if cursor.len() > 4096 {
                    return Err(FileStorageError(
                        "S3 version listing cursor is invalid".into(),
                    ));
                }
                let bytes = URL_SAFE_NO_PAD
                    .decode(cursor)
                    .map_err(|_| FileStorageError("S3 version listing cursor is invalid".into()))?;
                let cursor: S3VersionListCursor = serde_json::from_slice(&bytes)
                    .map_err(|_| FileStorageError("S3 version listing cursor is invalid".into()))?;
                if cursor.prefix != content_key
                    || ![content_key.as_str(), manifest_key.as_str()]
                        .contains(&cursor.key_marker.as_str())
                    || !valid_list_version_marker(&cursor.version_id_marker)
                {
                    return Err(FileStorageError(
                        "S3 version listing cursor is invalid".into(),
                    ));
                }
                Ok(cursor)
            })
            .transpose()?;

        let mut query = vec![
            ("versions".to_owned(), String::new()),
            ("prefix".to_owned(), content_key.clone()),
            ("max-keys".to_owned(), limit.to_string()),
        ];
        if let Some(cursor) = &cursor {
            query.push(("key-marker".to_owned(), cursor.key_marker.clone()));
            query.push((
                "version-id-marker".to_owned(),
                cursor.version_id_marker.clone(),
            ));
        }
        let expected_query = query
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect::<Vec<_>>();
        let options = SignedUrlOptions::default().with_query(query.iter().cloned());
        let signed_url = self
            .runtime
            .block_on(self.signer.signed_url_opts(
                Method::GET,
                &ObjectPath::from(""),
                Duration::from_secs(60),
                &options,
            ))
            .map_err(|_| FileStorageError("S3 version listing could not be signed".into()))?;
        self.validate_management_url(&signed_url, &expected_query)?;
        let (status, body) = self.runtime.block_on(async {
            let response = self
                .management_client
                .get(signed_url)
                .send()
                .await
                .map_err(|_| FileStorageError("S3 version history is unavailable".into()))?;
            if response
                .content_length()
                .is_some_and(|size| size > S3_VERSION_LIST_RESPONSE_MAX_BYTES as u64)
            {
                return Err(FileStorageError(
                    "S3 version history response is too large".into(),
                ));
            }
            let status = response.status().as_u16();
            let mut body = Vec::new();
            let mut stream = response.bytes_stream();
            while let Some(chunk) = stream
                .try_next()
                .await
                .map_err(|_| FileStorageError("S3 version history is unavailable".into()))?
            {
                let new_len = body
                    .len()
                    .checked_add(chunk.len())
                    .filter(|length| *length <= S3_VERSION_LIST_RESPONSE_MAX_BYTES)
                    .ok_or_else(|| {
                        FileStorageError("S3 version history response is too large".into())
                    })?;
                body.reserve(new_len - body.len());
                body.extend_from_slice(&chunk);
            }
            Ok::<_, FileStorageError>((status, body))
        })?;
        if status != 200 {
            return Err(FileStorageError("S3 version history is unavailable".into()));
        }
        parse_s3_version_list(&body, &content_key, &manifest_key, limit, cursor.as_ref())
    }

    /// Returns the provider-issued version ID for one object in a private
    /// FileRef. A null/unversioned object cannot receive a confirmed WORM lock.
    pub fn current_file_object_version(
        &self,
        tenant_id: i64,
        file_ref: &str,
        object: S3FileObjectKind,
    ) -> Result<String, FileStorageError> {
        let path = self.file_object_path(tenant_id, file_ref, object)?;
        let metadata = self
            .runtime
            .block_on(self.store.head(&path))
            .map_err(|_| FileStorageError("S3 file object version is unavailable".into()))?;
        let version = metadata
            .version
            .ok_or_else(|| FileStorageError("S3 object versioning is not active".into()))?;
        validate_object_version_id(&version)?;
        Ok(version)
    }

    /// Reads retention and Legal Hold for a single, explicit version belonging
    /// to the tenant-scoped content or manifest object of a FileRef.
    pub fn file_object_lock_status(
        &self,
        tenant_id: i64,
        file_ref: &str,
        object: S3FileObjectKind,
        version_id: &str,
    ) -> Result<S3ObjectVersionLockStatus, FileStorageError> {
        self.require_object_lock_ready()?;
        validate_object_version_id(version_id)?;
        let path = self.file_object_path(tenant_id, file_ref, object)?;
        let retention = self.read_object_retention(&path, version_id)?;
        let legal_hold = self.read_object_legal_hold(&path, version_id)?;
        Ok(S3ObjectVersionLockStatus {
            version_id: version_id.to_owned(),
            retention,
            legal_hold,
        })
    }

    /// Applies a fixed retention period to one exact object version. Governance
    /// bypass is never sent. The requested state is read back before success is
    /// reported, and existing retention may only be extended or strengthened.
    pub fn set_file_object_retention(
        &self,
        tenant_id: i64,
        file_ref: &str,
        object: S3FileObjectKind,
        version_id: &str,
        retention: S3ObjectRetention,
    ) -> Result<S3ObjectRetention, FileStorageError> {
        self.require_object_lock_ready()?;
        validate_object_version_id(version_id)?;
        if retention.retain_until <= Utc::now()
            || retention.retain_until.timestamp_subsec_nanos() != 0
        {
            return Err(FileStorageError(
                "S3 retention must be a future UTC date with whole-second precision".into(),
            ));
        }
        let path = self.file_object_path(tenant_id, file_ref, object)?;
        let current = self.read_object_retention(&path, version_id)?;
        validate_retention_transition(current.as_ref(), &retention)?;
        let mode = match retention.mode {
            S3RetentionMode::Governance => "GOVERNANCE",
            S3RetentionMode::Compliance => "COMPLIANCE",
        };
        let retain_until = retention
            .retain_until
            .to_rfc3339_opts(SecondsFormat::Secs, true);
        let body = format!(
            "<Retention xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Mode>{mode}</Mode><RetainUntilDate>{retain_until}</RetainUntilDate></Retention>"
        );
        self.object_lock_request(
            Method::PUT,
            &path,
            "retention",
            version_id,
            Some(body.as_bytes()),
        )
        .and_then(|(status, _)| {
            if status == 200 {
                Ok(())
            } else {
                Err(FileStorageError(
                    "S3 object retention could not be applied".into(),
                ))
            }
        })?;
        let confirmed = self.read_object_retention(&path, version_id).map_err(|_| {
            FileStorageError(
                "S3 retention may have been applied, but its provider state could not be confirmed"
                    .into(),
            )
        })?;
        if confirmed.as_ref() != Some(&retention) {
            return Err(FileStorageError(
                "S3 object retention could not be confirmed".into(),
            ));
        }
        Ok(retention)
    }

    /// Sets or releases Legal Hold on one exact object version and verifies the
    /// resulting provider state. Authorization and audit belong to the caller.
    pub fn set_file_object_legal_hold(
        &self,
        tenant_id: i64,
        file_ref: &str,
        object: S3FileObjectKind,
        version_id: &str,
        enabled: bool,
    ) -> Result<bool, FileStorageError> {
        self.require_object_lock_ready()?;
        validate_object_version_id(version_id)?;
        let path = self.file_object_path(tenant_id, file_ref, object)?;
        let status = if enabled { "ON" } else { "OFF" };
        let body = format!(
            "<LegalHold xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Status>{status}</Status></LegalHold>"
        );
        let (status, _) = self.object_lock_request(
            Method::PUT,
            &path,
            "legal-hold",
            version_id,
            Some(body.as_bytes()),
        )?;
        if status != 200 {
            return Err(FileStorageError(
                "S3 Legal Hold could not be updated".into(),
            ));
        }
        let legal_hold = self
            .read_object_legal_hold(&path, version_id)
            .map_err(|_| {
                FileStorageError(
                    "S3 Legal Hold may have changed, but its provider state could not be confirmed"
                        .into(),
                )
            })?;
        if legal_hold != enabled {
            return Err(FileStorageError(
                "S3 Legal Hold could not be confirmed".into(),
            ));
        }
        Ok(legal_hold)
    }

    /// Restores a verified `(content_version_id, manifest_version_id)` pair as
    /// new current objects under the same tenant FileRef without deleting prior
    /// versions or sending any Governance bypass.
    pub fn restore_file_version(
        &self,
        tenant_id: i64,
        file_ref: &str,
        content_version_id: &str,
        manifest_version_id: &str,
        max_size_bytes: u64,
    ) -> Result<StoredFile, FileStorageError> {
        if tenant_id < 0 || max_size_bytes == 0 || max_size_bytes > MAX_UPLOAD_BYTES {
            return Err(FileStorageError(
                "file tenant or size limit is invalid".into(),
            ));
        }
        validate_object_version_id(content_version_id)?;
        validate_object_version_id(manifest_version_id)?;
        let manifest_path = self.object_path(tenant_id, file_ref, false, true)?;
        let object_path = self.object_path(tenant_id, file_ref, false, false)?;

        let manifest_obj = self
            .runtime
            .block_on(self.store.get_opts(
                &manifest_path,
                GetOptions {
                    version: Some(manifest_version_id.to_owned()),
                    ..GetOptions::default()
                },
            ))
            .map_err(|_| FileStorageError("requested S3 manifest version is unavailable".into()))?;
        if manifest_obj.meta.size == 0
            || manifest_obj.meta.size > S3_MANIFEST_MAX_BYTES
            || manifest_obj
                .meta
                .version
                .as_deref()
                .is_some_and(|version| version != manifest_version_id)
        {
            return Err(FileStorageError(
                "requested S3 manifest version is invalid".into(),
            ));
        }
        let expected_manifest_size = manifest_obj.meta.size;
        let manifest_bytes = self.runtime.block_on(manifest_obj.bytes()).map_err(|_| {
            FileStorageError("requested S3 manifest version could not be read".into())
        })?;
        if manifest_bytes.len() as u64 != expected_manifest_size {
            return Err(FileStorageError(
                "requested S3 manifest version is invalid".into(),
            ));
        }
        let metadata =
            parse_s3_file_manifest(file_ref, tenant_id, max_size_bytes, &manifest_bytes)?;

        let content_obj = self
            .runtime
            .block_on(self.store.get_opts(
                &object_path,
                GetOptions {
                    version: Some(content_version_id.to_owned()),
                    ..GetOptions::default()
                },
            ))
            .map_err(|_| FileStorageError("requested S3 content version is unavailable".into()))?;
        if content_obj.meta.size != metadata.size_bytes
            || content_obj
                .meta
                .version
                .as_deref()
                .is_some_and(|version| version != content_version_id)
        {
            return Err(FileStorageError(
                "requested S3 content version does not match manifest metadata".into(),
            ));
        }

        let temp_path = std::env::temp_dir().join(format!(
            ".zelyra-s3-restore-{}-{}.tmp",
            std::process::id(),
            random_uuid()?
        ));
        let mut spool = create_private_file(&temp_path).map_err(|_| {
            FileStorageError("S3 version restore could not allocate private staging".into())
        })?;
        let verify_result = self.runtime.block_on(async {
            let mut size = 0_u64;
            let mut digest = Sha256::new();
            let mut prefix = Vec::with_capacity(8);
            let mut stream = content_obj.into_stream();
            while let Some(chunk) = stream.try_next().await.map_err(|_| {
                FileStorageError("requested S3 content version failed to stream".into())
            })? {
                size = size
                    .checked_add(chunk.len() as u64)
                    .ok_or_else(|| FileStorageError("restored file size is invalid".into()))?;
                if size > metadata.size_bytes {
                    return Err(FileStorageError("restored file size is invalid".into()));
                }
                let prefix_len = 8_usize.saturating_sub(prefix.len()).min(chunk.len());
                prefix.extend_from_slice(&chunk[..prefix_len]);
                digest.update(&chunk);
                spool.write_all(&chunk).map_err(|_| {
                    FileStorageError("S3 version restore could not write private staging".into())
                })?;
            }
            if size != metadata.size_bytes {
                return Err(FileStorageError("restored file size is invalid".into()));
            }
            Ok::<_, FileStorageError>((format!("{:x}", digest.finalize()), prefix))
        });
        let (actual_sha256, prefix) = match verify_result {
            Ok(result) => result,
            Err(error) => {
                drop(spool);
                let _ = std::fs::remove_file(&temp_path);
                return Err(error);
            }
        };
        if !super::constant_time_hex_eq(&actual_sha256, &metadata.sha256)
            || detect_media_type(&prefix) != Some(metadata.media_type)
            || spool.seek(SeekFrom::Start(0)).is_err()
        {
            drop(spool);
            let _ = std::fs::remove_file(&temp_path);
            return Err(FileStorageError(
                "restored S3 content does not match its manifest".into(),
            ));
        }

        let mut upload = match self.runtime.block_on(
            self.store
                .put_multipart_opts(&object_path, PutMultipartOptions::default()),
        ) {
            Ok(upload) => upload,
            Err(_) => {
                drop(spool);
                let _ = std::fs::remove_file(&temp_path);
                return Err(FileStorageError(
                    "S3 version restore upload could not be started".into(),
                ));
            }
        };
        let upload_result = self.runtime.block_on(async {
            let mut buffer = vec![0_u8; S3_PART_SIZE];
            loop {
                let mut filled = 0;
                while filled < buffer.len() {
                    let count = spool.read(&mut buffer[filled..]).map_err(|_| {
                        FileStorageError("S3 version restore could not read staging".into())
                    })?;
                    if count == 0 {
                        break;
                    }
                    filled += count;
                }
                if filled == 0 {
                    break;
                }
                upload
                    .put_part(buffer[..filled].to_vec().into())
                    .await
                    .map_err(|_| FileStorageError("S3 version restore upload failed".into()))?;
            }
            Ok::<_, FileStorageError>(())
        });
        drop(spool);
        let _ = std::fs::remove_file(&temp_path);
        if let Err(error) = upload_result {
            let _ = self.runtime.block_on(upload.abort());
            return Err(error);
        }
        if self.runtime.block_on(upload.complete()).is_err() {
            let _ = self.runtime.block_on(upload.abort());
            return Err(FileStorageError(
                "S3 version restore upload could not complete".into(),
            ));
        }
        let manifest_text = format!(
            "{}\n{}\n{}\n{}\n{}\n",
            metadata.file_ref,
            metadata.tenant_id,
            metadata.media_type,
            metadata.size_bytes,
            metadata.sha256
        );
        self.runtime
            .block_on(self.store.put(&manifest_path, manifest_text.into()))
            .map_err(|_| FileStorageError("S3 manifest version restore failed".into()))?;
        Ok(metadata)
    }

    fn file_object_path(
        &self,
        tenant_id: i64,
        file_ref: &str,
        object: S3FileObjectKind,
    ) -> Result<ObjectPath, FileStorageError> {
        self.object_path(
            tenant_id,
            file_ref,
            false,
            object == S3FileObjectKind::Manifest,
        )
    }

    fn require_object_lock_ready(&self) -> Result<(), FileStorageError> {
        if self.bucket_versioning_status()? != S3BucketVersioningStatus::Enabled {
            return Err(FileStorageError(
                "S3 Object Lock requires active bucket versioning".into(),
            ));
        }
        if !matches!(
            self.bucket_object_lock_status()?,
            S3ObjectLockStatus::Enabled { .. }
        ) {
            return Err(FileStorageError(
                "S3 Object Lock is not confirmed as enabled".into(),
            ));
        }
        Ok(())
    }

    fn ensure_file_ref_is_not_locked(
        &self,
        tenant_id: i64,
        file_ref: &str,
    ) -> Result<(), FileStorageError> {
        let lock_status = self.bucket_object_lock_status().map_err(|_| {
            FileStorageError(
                "S3 Object Lock configuration cannot be confirmed; FileRef deletion was denied"
                    .into(),
            )
        })?;
        match lock_status {
            S3ObjectLockStatus::NotEnabled => return Ok(()),
            S3ObjectLockStatus::Unsupported => {
                return Err(FileStorageError(
                    "S3 Object Lock configuration cannot be confirmed; FileRef deletion was denied"
                        .into(),
                ));
            }
            S3ObjectLockStatus::Enabled { .. } => {}
        }
        if self.bucket_versioning_status().map_err(|_| {
            FileStorageError(
                "S3 Object Lock versioning cannot be confirmed; FileRef deletion was denied".into(),
            )
        })? != S3BucketVersioningStatus::Enabled
        {
            return Err(FileStorageError(
                "S3 Object Lock versioning cannot be confirmed; FileRef deletion was denied".into(),
            ));
        }

        for object in [S3FileObjectKind::Manifest, S3FileObjectKind::Content] {
            let path = self.file_object_path(tenant_id, file_ref, object)?;
            let metadata = match self.runtime.block_on(self.store.head(&path)) {
                Ok(metadata) => metadata,
                Err(object_store::Error::NotFound { .. }) => continue,
                Err(_) => {
                    return Err(FileStorageError(
                        "S3 FileRef Object Lock state cannot be confirmed; deletion was denied"
                            .into(),
                    ));
                }
            };
            let version = metadata.version.ok_or_else(|| {
                FileStorageError(
                    "S3 FileRef version cannot be confirmed; deletion was denied".into(),
                )
            })?;
            validate_object_version_id(&version)?;
            let lock_status = S3ObjectVersionLockStatus {
                version_id: version.clone(),
                retention: self.read_object_retention(&path, &version)?,
                legal_hold: self.read_object_legal_hold(&path, &version)?,
            };
            if object_version_is_protected(&lock_status) {
                return Err(FileStorageError(
                    "S3 FileRef is protected by active Object Lock; deletion was denied".into(),
                ));
            }
        }
        Ok(())
    }

    fn read_object_retention(
        &self,
        path: &ObjectPath,
        version_id: &str,
    ) -> Result<Option<S3ObjectRetention>, FileStorageError> {
        let (status, body) =
            self.object_lock_request(Method::GET, path, "retention", version_id, None)?;
        if status == 200 {
            return parse_s3_object_retention(&body).map(Some);
        }
        if status == 404
            && parse_s3_error_code(&body).as_deref() == Some("NoSuchObjectLockConfiguration")
        {
            return Ok(None);
        }
        Err(FileStorageError(
            "S3 object retention status is unavailable".into(),
        ))
    }

    fn read_object_legal_hold(
        &self,
        path: &ObjectPath,
        version_id: &str,
    ) -> Result<bool, FileStorageError> {
        let (status, body) =
            self.object_lock_request(Method::GET, path, "legal-hold", version_id, None)?;
        if status != 200 {
            return Err(FileStorageError(
                "S3 Legal Hold status is unavailable".into(),
            ));
        }
        parse_s3_object_legal_hold(&body)
    }

    fn object_lock_request(
        &self,
        method: Method,
        path: &ObjectPath,
        subresource: &str,
        version_id: &str,
        body: Option<&[u8]>,
    ) -> Result<(u16, Vec<u8>), FileStorageError> {
        if !matches!(subresource, "retention" | "legal-hold") {
            return Err(FileStorageError(
                "S3 object lock operation is invalid".into(),
            ));
        }
        validate_object_version_id(version_id)?;
        let mut options =
            SignedUrlOptions::default().with_query([(subresource, ""), ("versionId", version_id)]);
        let content_md5 = body.map(|body| BASE64.encode(Md5::digest(body)));
        if let Some(content_md5) = &content_md5 {
            let header = HeaderValue::from_str(content_md5)
                .map_err(|_| FileStorageError("S3 object lock checksum is invalid".into()))?;
            options = options.with_signed_header(HeaderName::from_static("content-md5"), header);
        }
        let signed_url = self
            .runtime
            .block_on(self.signer.signed_url_opts(
                method.clone(),
                path,
                Duration::from_secs(60),
                &options,
            ))
            .map_err(|_| FileStorageError("S3 object lock request could not be signed".into()))?;
        self.validate_management_url(&signed_url, &[(subresource, ""), ("versionId", version_id)])?;
        let mut request = self.management_client.request(method, signed_url);
        if let (Some(body), Some(content_md5)) = (body, content_md5) {
            request = request
                .header("content-md5", content_md5)
                .body(body.to_vec());
        }
        self.runtime.block_on(async {
            let response = request
                .send()
                .await
                .map_err(|_| FileStorageError("S3 object lock request is unavailable".into()))?;
            read_bounded_s3_response(response).await
        })
    }

    fn validate_management_url(
        &self,
        signed_url: &Url,
        expected_query: &[(&str, &str)],
    ) -> Result<(), FileStorageError> {
        let expected_scheme = if self.allow_http { "http" } else { "https" };
        if signed_url.scheme() != expected_scheme
            || !signed_url
                .host_str()
                .is_some_and(|host| host.eq_ignore_ascii_case(&self.endpoint_host))
            || signed_url.port_or_known_default() != Some(self.endpoint_port)
            || expected_query.iter().any(|(key, value)| {
                signed_url
                    .query_pairs()
                    .filter(|(candidate, _)| candidate == key)
                    .count()
                    != 1
                    || !signed_url
                        .query_pairs()
                        .any(|(candidate, actual)| candidate == *key && actual == *value)
            })
        {
            return Err(FileStorageError(
                "S3 object lock request target is invalid".into(),
            ));
        }
        Ok(())
    }

    fn get_bucket_configuration(
        &self,
        subresource: &str,
    ) -> Result<(u16, Vec<u8>), FileStorageError> {
        let options = SignedUrlOptions::default().with_query([(subresource, "")]);
        let signed_url = self
            .runtime
            .block_on(self.signer.signed_url_opts(
                Method::GET,
                &ObjectPath::from(""),
                Duration::from_secs(60),
                &options,
            ))
            .map_err(|_| FileStorageError("S3 bucket versioning status is unavailable".into()))?;
        let expected_scheme = if self.allow_http { "http" } else { "https" };
        let signed_port = signed_url.port_or_known_default();
        if signed_url.scheme() != expected_scheme
            || !signed_url
                .host_str()
                .is_some_and(|host| host.eq_ignore_ascii_case(&self.endpoint_host))
            || signed_port != Some(self.endpoint_port)
            || signed_url
                .query_pairs()
                .filter(|(key, _)| key == subresource)
                .count()
                != 1
        {
            return Err(FileStorageError(
                "S3 bucket configuration is unavailable".into(),
            ));
        }
        self.runtime.block_on(async {
            let response = self
                .management_client
                .get(signed_url)
                .send()
                .await
                .map_err(|_| FileStorageError("S3 bucket configuration is unavailable".into()))?;
            if response
                .content_length()
                .is_some_and(|size| size > S3_BUCKET_CONFIG_RESPONSE_MAX_BYTES as u64)
            {
                return Err(FileStorageError(
                    "S3 bucket configuration response is too large".into(),
                ));
            }
            let status = response.status().as_u16();
            let mut body = Vec::new();
            let mut stream = response.bytes_stream();
            while let Some(chunk) = stream
                .try_next()
                .await
                .map_err(|_| FileStorageError("S3 bucket configuration is unavailable".into()))?
            {
                let new_len = body
                    .len()
                    .checked_add(chunk.len())
                    .filter(|length| *length <= S3_BUCKET_CONFIG_RESPONSE_MAX_BYTES)
                    .ok_or_else(|| {
                        FileStorageError("S3 bucket configuration response is too large".into())
                    })?;
                body.reserve(new_len - body.len());
                body.extend_from_slice(&chunk);
            }
            Ok((status, body))
        })
    }

    fn object_path(
        &self,
        tenant_id: i64,
        file_ref: &str,
        staging: bool,
        manifest: bool,
    ) -> Result<ObjectPath, FileStorageError> {
        if tenant_id < 0 || !is_canonical_uuid(file_ref) {
            return Err(FileStorageError("invalid tenant or file reference".into()));
        }
        let key = if staging {
            format!("{}/staging/{tenant_id}/{file_ref}", self.prefix)
        } else {
            format!(
                "{}/tenants/{tenant_id}/{file_ref}{}",
                self.prefix,
                if manifest { ".meta" } else { "" }
            )
        };
        ObjectPath::parse(&key)
            .map_err(|_| FileStorageError("S3 object reference is invalid".into()))
    }

    fn read_file_metadata(
        &self,
        tenant_id: i64,
        file_ref: &str,
        max_size_bytes: u64,
    ) -> Result<StoredFile, FileStorageError> {
        if tenant_id < 0 || max_size_bytes == 0 || max_size_bytes > MAX_UPLOAD_BYTES {
            return Err(FileStorageError(
                "file tenant or size limit is invalid".into(),
            ));
        }
        let manifest_path = self.object_path(tenant_id, file_ref, false, true)?;
        let manifest_meta = self
            .runtime
            .block_on(self.store.head(&manifest_path))
            .map_err(|_| FileStorageError("stored file manifest is unavailable".into()))?;
        if manifest_meta.size == 0 || manifest_meta.size > S3_MANIFEST_MAX_BYTES {
            return Err(FileStorageError("stored file manifest is invalid".into()));
        }
        let manifest = self
            .runtime
            .block_on(self.store.get_opts(
                &manifest_path,
                GetOptions {
                    range: Some((0..manifest_meta.size).into()),
                    version: manifest_meta.version.clone(),
                    ..GetOptions::default()
                },
            ))
            .map_err(|_| FileStorageError("stored file manifest is invalid".into()))?;
        if manifest.meta.size != manifest_meta.size
            || manifest.meta.version != manifest_meta.version
        {
            return Err(FileStorageError("stored file manifest is invalid".into()));
        }
        let manifest = self
            .runtime
            .block_on(manifest.bytes())
            .map_err(|_| FileStorageError("stored file manifest is invalid".into()))?;
        if manifest.len() as u64 != manifest_meta.size {
            return Err(FileStorageError("stored file manifest is invalid".into()));
        }
        let metadata = parse_s3_file_manifest(file_ref, tenant_id, max_size_bytes, &manifest)?;
        let object_path = self.object_path(tenant_id, file_ref, false, false)?;
        let object_meta = self
            .runtime
            .block_on(self.store.head(&object_path))
            .map_err(|_| FileStorageError("stored file is unavailable".into()))?;
        if object_meta.size != metadata.size_bytes {
            return Err(FileStorageError("stored file size is invalid".into()));
        }
        Ok(metadata)
    }

    fn list_file_metadata(
        &self,
        tenant_id: i64,
        after_file_ref: Option<&str>,
        limit: usize,
        max_size_bytes: u64,
    ) -> Result<super::FileStoragePage, FileStorageError> {
        if tenant_id < 0 {
            return Err(FileStorageError("file listing tenant is invalid".into()));
        }
        if limit == 0 || limit > super::MAX_FILE_LIST_PAGE_SIZE {
            return Err(FileStorageError(format!(
                "file listing limit must be between 1 and {}",
                super::MAX_FILE_LIST_PAGE_SIZE
            )));
        }
        if max_size_bytes == 0 || max_size_bytes > MAX_UPLOAD_BYTES {
            return Err(FileStorageError("file size limit is invalid".into()));
        }
        if let Some(cursor) = after_file_ref {
            if !is_canonical_uuid(cursor) {
                return Err(FileStorageError("file listing cursor is invalid".into()));
            }
        }
        let tenant_prefix = format!("{}/tenants/{tenant_id}/", self.prefix);
        let list_prefix = ObjectPath::parse(format!("{}/tenants/{tenant_id}", self.prefix))
            .map_err(|_| FileStorageError("S3 tenant namespace is invalid".into()))?;
        let mut objects = self.store.list(Some(&list_prefix));
        let mut file_refs = self.runtime.block_on(async {
            let mut candidates = Vec::new();
            let mut inspected = 0_usize;
            while let Some(object) = objects
                .try_next()
                .await
                .map_err(|_| FileStorageError("S3 file listing is unavailable".into()))?
            {
                inspected += 1;
                if inspected > super::MAX_FILE_LIST_DIRECTORY_ENTRIES {
                    return Err(FileStorageError(
                        "tenant storage namespace exceeds the bounded listing scan".into(),
                    ));
                }
                let path = object.location.as_ref();
                let Some(name) = path.strip_prefix(&tenant_prefix) else {
                    continue;
                };
                let Some(file_ref) = name.strip_suffix(".meta") else {
                    continue;
                };
                if file_ref.contains('/') || !is_canonical_uuid(file_ref) {
                    return Err(FileStorageError(
                        "S3 tenant namespace contains an invalid metadata name".into(),
                    ));
                }
                if after_file_ref.is_none_or(|cursor| file_ref > cursor) {
                    candidates.push(file_ref.to_owned());
                }
            }
            Ok::<_, FileStorageError>(candidates)
        })?;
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
        Ok(super::FileStoragePage { files, next_cursor })
    }
}

fn parse_s3_version_list(
    body: &[u8],
    content_key: &str,
    manifest_key: &str,
    limit: usize,
    expected_cursor: Option<&S3VersionListCursor>,
) -> Result<S3FileVersionPage, FileStorageError> {
    let invalid = || FileStorageError("S3 version history response is invalid".into());
    let response: S3VersionListXml =
        quick_xml::de::from_reader(io::Cursor::new(body)).map_err(|_| invalid())?;
    let mut prefix = None;
    let mut is_truncated = None;
    let mut next_key_marker = None;
    let mut next_version_id_marker = None;
    let mut echoed_key_marker = None;
    let mut echoed_version_id_marker = None;
    let mut echoed_max_keys = None;
    let mut entries = Vec::new();
    for item in response.entries {
        match item {
            S3VersionListXmlEntry::Prefix(value) => {
                if prefix.replace(value).is_some() {
                    return Err(invalid());
                }
            }
            S3VersionListXmlEntry::KeyMarker(value) => {
                if echoed_key_marker.replace(value).is_some() {
                    return Err(invalid());
                }
            }
            S3VersionListXmlEntry::VersionIdMarker(value) => {
                if echoed_version_id_marker.replace(value).is_some() {
                    return Err(invalid());
                }
            }
            S3VersionListXmlEntry::MaxKeys(value) => {
                if echoed_max_keys.replace(value).is_some() {
                    return Err(invalid());
                }
            }
            S3VersionListXmlEntry::IsTruncated(value) => {
                if is_truncated.replace(value).is_some() {
                    return Err(invalid());
                }
            }
            S3VersionListXmlEntry::NextKeyMarker(value) => {
                if next_key_marker.replace(value).is_some() {
                    return Err(invalid());
                }
            }
            S3VersionListXmlEntry::NextVersionIdMarker(value) => {
                if next_version_id_marker.replace(value).is_some() {
                    return Err(invalid());
                }
            }
            S3VersionListXmlEntry::Version(entry) => entries.push((entry, false)),
            S3VersionListXmlEntry::DeleteMarker(entry) => entries.push((entry, true)),
            S3VersionListXmlEntry::Name(name) => {
                if name.is_empty() {
                    return Err(invalid());
                }
            }
        }
    }
    let is_truncated = is_truncated.ok_or_else(invalid)?;
    if prefix.as_deref() != Some(content_key) || entries.len() > limit {
        return Err(invalid());
    }
    let expected_key_marker = expected_cursor.map_or("", |cursor| cursor.key_marker.as_str());
    let expected_version_id_marker =
        expected_cursor.map_or("", |cursor| cursor.version_id_marker.as_str());
    if echoed_key_marker
        .as_deref()
        .is_some_and(|marker| marker != expected_key_marker)
        || echoed_version_id_marker
            .as_deref()
            .is_some_and(|marker| marker != expected_version_id_marker)
        || echoed_max_keys.is_some_and(|max_keys| max_keys != limit)
    {
        return Err(invalid());
    }
    let mut versions = Vec::with_capacity(entries.len());
    for (entry, is_delete_marker) in entries {
        let object = match entry.key.as_str() {
            key if key == content_key => S3FileObjectKind::Content,
            key if key == manifest_key => S3FileObjectKind::Manifest,
            _ => {
                return Err(FileStorageError(
                    "S3 version history contains an object outside this FileRef".into(),
                ));
            }
        };
        if !valid_list_version_marker(&entry.version_id)
            || (is_delete_marker && entry.size_bytes.is_some())
            || (!is_delete_marker && entry.size_bytes.is_none())
            || entry.size_bytes.is_some_and(|size| match object {
                S3FileObjectKind::Content => size > MAX_UPLOAD_BYTES,
                S3FileObjectKind::Manifest => size == 0 || size > S3_MANIFEST_MAX_BYTES,
            })
        {
            return Err(invalid());
        }
        let last_modified = DateTime::parse_from_rfc3339(&entry.last_modified)
            .map_err(|_| invalid())?
            .with_timezone(&Utc);
        versions.push(S3FileVersion {
            object,
            version_id: entry.version_id,
            last_modified,
            size_bytes: entry.size_bytes,
            is_latest: entry.is_latest,
            is_delete_marker,
        });
    }
    let next_cursor = if is_truncated {
        let key_marker = next_key_marker
            .filter(|key| [content_key, manifest_key].contains(&key.as_str()))
            .ok_or_else(|| FileStorageError("S3 version history cursor is invalid".into()))?;
        let version_id_marker = next_version_id_marker
            .filter(|version| valid_list_version_marker(version))
            .ok_or_else(|| FileStorageError("S3 version history cursor is invalid".into()))?;
        let cursor = S3VersionListCursor {
            prefix: content_key.to_owned(),
            key_marker,
            version_id_marker,
        };
        let bytes = serde_json::to_vec(&cursor)
            .map_err(|_| FileStorageError("S3 version history cursor is invalid".into()))?;
        Some(URL_SAFE_NO_PAD.encode(bytes))
    } else {
        None
    };
    Ok(S3FileVersionPage {
        versions,
        next_cursor,
    })
}

fn parse_s3_file_manifest(
    file_ref: &str,
    tenant_id: i64,
    max_size_bytes: u64,
    encoded: &[u8],
) -> Result<StoredFile, FileStorageError> {
    if encoded.len() as u64 > S3_MANIFEST_MAX_BYTES || !is_canonical_uuid(file_ref) {
        return Err(FileStorageError("stored file manifest is invalid".into()));
    }
    let manifest = std::str::from_utf8(encoded)
        .map_err(|_| FileStorageError("stored file manifest is invalid".into()))?;
    let mut fields = manifest.lines();
    let stored_ref = fields.next().unwrap_or_default();
    let stored_tenant = fields.next().and_then(|value| value.parse::<i64>().ok());
    let media_type = match fields.next().unwrap_or_default() {
        "application/pdf" => "application/pdf",
        "image/png" => "image/png",
        "image/jpeg" => "image/jpeg",
        _ => return Err(FileStorageError("stored file manifest is invalid".into())),
    };
    let size_bytes = fields
        .next()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|size| *size > 0 && *size <= max_size_bytes && *size <= MAX_UPLOAD_BYTES)
        .ok_or_else(|| FileStorageError("stored file manifest is invalid".into()))?;
    let sha256 = fields.next().unwrap_or_default();
    if fields.next().is_some()
        || stored_ref != file_ref
        || stored_tenant != Some(tenant_id)
        || !is_sha256_hex(sha256)
    {
        return Err(FileStorageError("stored file manifest is invalid".into()));
    }
    Ok(StoredFile {
        file_ref: file_ref.to_owned(),
        tenant_id,
        media_type,
        size_bytes,
        sha256: sha256.to_owned(),
    })
}

fn validate_retention_transition(
    current: Option<&S3ObjectRetention>,
    requested: &S3ObjectRetention,
) -> Result<(), FileStorageError> {
    if current.is_some_and(|existing| {
        requested.retain_until < existing.retain_until
            || (existing.mode == S3RetentionMode::Compliance
                && requested.mode != S3RetentionMode::Compliance)
    }) {
        return Err(FileStorageError(
            "S3 retention cannot be shortened or weaken Compliance mode".into(),
        ));
    }
    Ok(())
}

fn object_version_is_protected(status: &S3ObjectVersionLockStatus) -> bool {
    status.legal_hold
        || status
            .retention
            .as_ref()
            .is_some_and(|retention| retention.retain_until > Utc::now())
}

fn validate_object_version_id(version_id: &str) -> Result<(), FileStorageError> {
    if version_id.is_empty()
        || version_id.len() > 1024
        || version_id == "null"
        || version_id.chars().any(char::is_control)
    {
        return Err(FileStorageError(
            "S3 object version ID is invalid or not versioned".into(),
        ));
    }
    Ok(())
}

fn valid_list_version_marker(version_id: &str) -> bool {
    !version_id.is_empty() && version_id.len() <= 1024 && !version_id.chars().any(char::is_control)
}

async fn read_bounded_s3_response(
    response: reqwest::Response,
) -> Result<(u16, Vec<u8>), FileStorageError> {
    if response
        .content_length()
        .is_some_and(|size| size > S3_BUCKET_CONFIG_RESPONSE_MAX_BYTES as u64)
    {
        return Err(FileStorageError(
            "S3 object lock response is too large".into(),
        ));
    }
    let status = response.status().as_u16();
    let mut body = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream
        .try_next()
        .await
        .map_err(|_| FileStorageError("S3 object lock response is unavailable".into()))?
    {
        let new_len = body
            .len()
            .checked_add(chunk.len())
            .filter(|length| *length <= S3_BUCKET_CONFIG_RESPONSE_MAX_BYTES)
            .ok_or_else(|| FileStorageError("S3 object lock response is too large".into()))?;
        body.reserve(new_len - body.len());
        body.extend_from_slice(&chunk);
    }
    Ok((status, body))
}

fn parse_s3_object_lock_response(
    status: u16,
    body: &[u8],
) -> Result<S3ObjectLockStatus, FileStorageError> {
    match status {
        200 => parse_s3_object_lock_status(body),
        404 if parse_s3_error_code(body).as_deref()
            == Some("ObjectLockConfigurationNotFoundError") =>
        {
            Ok(S3ObjectLockStatus::NotEnabled)
        }
        501 => Ok(S3ObjectLockStatus::Unsupported),
        _ => Err(FileStorageError(
            "S3 bucket Object Lock status is unavailable".into(),
        )),
    }
}

fn parse_s3_object_retention(body: &[u8]) -> Result<S3ObjectRetention, FileStorageError> {
    let invalid = || FileStorageError("S3 object retention response is invalid".into());
    let mut reader = XmlReader::from_reader(io::Cursor::new(body));
    reader.config_mut().trim_text(true);
    let mut buffer = Vec::new();
    let mut stack = Vec::<Vec<u8>>::new();
    let mut root_seen = false;
    let mut root_complete = false;
    let mut mode = None::<String>;
    let mut retain_until = None::<String>;

    loop {
        match reader.read_event_into(&mut buffer) {
            Ok(Event::Start(event)) => {
                let name = event.local_name().as_ref().to_vec();
                if stack.is_empty() {
                    if root_seen || name != b"Retention" {
                        return Err(invalid());
                    }
                    root_seen = true;
                } else if root_complete
                    || stack.as_slice() != [b"Retention".as_slice()]
                    || match name.as_slice() {
                        b"Mode" => mode.replace(String::new()).is_some(),
                        b"RetainUntilDate" => retain_until.replace(String::new()).is_some(),
                        _ => true,
                    }
                {
                    return Err(invalid());
                }
                stack.push(name);
            }
            Ok(Event::Empty(_)) => return Err(invalid()),
            Ok(Event::Text(event)) => {
                let text = event.decode().map_err(|_| invalid())?;
                match stack.as_slice() {
                    [root, field]
                        if root.as_slice() == b"Retention" && field.as_slice() == b"Mode" =>
                    {
                        mode.as_mut().ok_or_else(invalid)?.push_str(&text)
                    }
                    [root, field]
                        if root.as_slice() == b"Retention"
                            && field.as_slice() == b"RetainUntilDate" =>
                    {
                        retain_until.as_mut().ok_or_else(invalid)?.push_str(&text)
                    }
                    [root] if root.as_slice() == b"Retention" && text.trim().is_empty() => {}
                    [] if text.trim().is_empty() => {}
                    _ => return Err(invalid()),
                }
            }
            Ok(Event::End(_)) => {
                stack.pop().ok_or_else(invalid)?;
                if stack.is_empty() {
                    root_complete = true;
                }
            }
            Ok(Event::DocType(_) | Event::CData(_) | Event::GeneralRef(_)) => {
                return Err(invalid());
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => return Err(invalid()),
        }
        buffer.clear();
    }
    if !root_seen || !root_complete || !stack.is_empty() {
        return Err(invalid());
    }
    let mode = match mode.as_deref().map(str::trim) {
        Some("GOVERNANCE") => S3RetentionMode::Governance,
        Some("COMPLIANCE") => S3RetentionMode::Compliance,
        _ => return Err(invalid()),
    };
    let retain_until =
        DateTime::parse_from_rfc3339(retain_until.as_deref().map(str::trim).ok_or_else(invalid)?)
            .map_err(|_| invalid())?
            .with_timezone(&Utc);
    Ok(S3ObjectRetention { mode, retain_until })
}

fn parse_s3_object_legal_hold(body: &[u8]) -> Result<bool, FileStorageError> {
    let invalid = || FileStorageError("S3 Legal Hold response is invalid".into());
    let mut reader = XmlReader::from_reader(io::Cursor::new(body));
    reader.config_mut().trim_text(true);
    let mut buffer = Vec::new();
    let mut stack = Vec::<Vec<u8>>::new();
    let mut root_seen = false;
    let mut root_complete = false;
    let mut status = None::<String>;

    loop {
        match reader.read_event_into(&mut buffer) {
            Ok(Event::Start(event)) => {
                let name = event.local_name().as_ref().to_vec();
                if stack.is_empty() {
                    if root_seen || name != b"LegalHold" {
                        return Err(invalid());
                    }
                    root_seen = true;
                } else if root_complete
                    || stack.as_slice() != [b"LegalHold".as_slice()]
                    || name != b"Status"
                    || status.replace(String::new()).is_some()
                {
                    return Err(invalid());
                }
                stack.push(name);
            }
            Ok(Event::Empty(_)) => return Err(invalid()),
            Ok(Event::Text(event)) => {
                let text = event.decode().map_err(|_| invalid())?;
                match stack.as_slice() {
                    [root, field]
                        if root.as_slice() == b"LegalHold" && field.as_slice() == b"Status" =>
                    {
                        status.as_mut().ok_or_else(invalid)?.push_str(&text)
                    }
                    [root] if root.as_slice() == b"LegalHold" && text.trim().is_empty() => {}
                    [] if text.trim().is_empty() => {}
                    _ => return Err(invalid()),
                }
            }
            Ok(Event::End(_)) => {
                stack.pop().ok_or_else(invalid)?;
                if stack.is_empty() {
                    root_complete = true;
                }
            }
            Ok(Event::DocType(_) | Event::CData(_) | Event::GeneralRef(_)) => {
                return Err(invalid());
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => return Err(invalid()),
        }
        buffer.clear();
    }
    if !root_seen || !root_complete || !stack.is_empty() {
        return Err(invalid());
    }
    match status.as_deref().map(str::trim) {
        Some("ON") => Ok(true),
        Some("OFF") => Ok(false),
        _ => Err(invalid()),
    }
}

fn build_s3_management_client(
    endpoint_host: &str,
    endpoint_addresses: &[SocketAddr],
    root_certificate_pem: Option<&str>,
) -> Result<reqwest::Client, FileStorageError> {
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(30));
    if endpoint_host.parse::<IpAddr>().is_err() {
        builder = builder.resolve_to_addrs(endpoint_host, endpoint_addresses);
    }
    if let Some(pem) = root_certificate_pem {
        let certificate = reqwest::Certificate::from_pem(pem.as_bytes())
            .map_err(|_| FileStorageError("S3 root certificate is invalid".into()))?;
        builder = builder.add_root_certificate(certificate);
    }
    builder
        .build()
        .map_err(|_| FileStorageError("S3 management client could not be built".into()))
}

fn parse_s3_bucket_versioning_status(
    body: &[u8],
) -> Result<S3BucketVersioningStatus, FileStorageError> {
    let mut reader = XmlReader::from_reader(io::Cursor::new(body));
    reader.config_mut().trim_text(true);
    let mut buffer = Vec::new();
    let mut root_seen = false;
    let mut root_complete = false;
    let mut depth = 0_usize;
    let mut status_seen = false;
    let mut status_depth = None;
    let mut mfa_delete_seen = false;
    let mut mfa_delete_depth = None;
    let mut status_text = String::new();

    loop {
        match reader.read_event_into(&mut buffer) {
            Ok(Event::Start(event)) => {
                let name = event.local_name();
                if !root_seen {
                    if name.as_ref() != b"VersioningConfiguration" {
                        return Err(FileStorageError(
                            "S3 bucket versioning response is invalid".into(),
                        ));
                    }
                    root_seen = true;
                    depth = 1;
                } else if root_complete
                    || depth == 0
                    || status_depth.is_some()
                    || mfa_delete_depth.is_some()
                {
                    return Err(FileStorageError(
                        "S3 bucket versioning response is invalid".into(),
                    ));
                } else {
                    if depth == 1 && name.as_ref() != b"Status" && name.as_ref() != b"MfaDelete" {
                        return Err(FileStorageError(
                            "S3 bucket versioning response is invalid".into(),
                        ));
                    }
                    if depth == 1 && name.as_ref() == b"Status" {
                        if status_seen {
                            return Err(FileStorageError(
                                "S3 bucket versioning response is invalid".into(),
                            ));
                        }
                        status_seen = true;
                        status_depth = Some(depth + 1);
                    }
                    if depth == 1 && name.as_ref() == b"MfaDelete" {
                        if mfa_delete_seen {
                            return Err(FileStorageError(
                                "S3 bucket versioning response is invalid".into(),
                            ));
                        }
                        mfa_delete_seen = true;
                        mfa_delete_depth = Some(depth + 1);
                    }
                    depth += 1;
                }
            }
            Ok(Event::Empty(event)) => {
                let name = event.local_name();
                if !root_seen {
                    if name.as_ref() != b"VersioningConfiguration" {
                        return Err(FileStorageError(
                            "S3 bucket versioning response is invalid".into(),
                        ));
                    }
                    root_seen = true;
                    root_complete = true;
                } else if root_complete
                    || depth == 0
                    || status_depth.is_some()
                    || mfa_delete_depth.is_some()
                {
                    return Err(FileStorageError(
                        "S3 bucket versioning response is invalid".into(),
                    ));
                } else if depth == 1 {
                    if name.as_ref() != b"Status" && name.as_ref() != b"MfaDelete" {
                        return Err(FileStorageError(
                            "S3 bucket versioning response is invalid".into(),
                        ));
                    }
                    if name.as_ref() == b"Status" {
                        if status_seen {
                            return Err(FileStorageError(
                                "S3 bucket versioning response is invalid".into(),
                            ));
                        }
                        status_seen = true;
                        status_text.clear();
                    }
                    if name.as_ref() == b"MfaDelete" {
                        if mfa_delete_seen {
                            return Err(FileStorageError(
                                "S3 bucket versioning response is invalid".into(),
                            ));
                        }
                        mfa_delete_seen = true;
                    }
                }
            }
            Ok(Event::Text(event)) => {
                let text = event.decode().map_err(|_| {
                    FileStorageError("S3 bucket versioning response is invalid".into())
                })?;
                if status_depth.is_some() {
                    status_text.push_str(&text);
                } else if mfa_delete_depth.is_none() && !text.trim().is_empty() {
                    return Err(FileStorageError(
                        "S3 bucket versioning response is invalid".into(),
                    ));
                }
            }
            Ok(Event::End(event)) => {
                let name = event.local_name();
                if depth == 0 {
                    return Err(FileStorageError(
                        "S3 bucket versioning response is invalid".into(),
                    ));
                }
                if status_depth == Some(depth) && name.as_ref() == b"Status" {
                    status_depth = None;
                }
                if mfa_delete_depth == Some(depth) && name.as_ref() == b"MfaDelete" {
                    mfa_delete_depth = None;
                }
                depth -= 1;
                if depth == 0 {
                    root_complete = true;
                }
            }
            Ok(Event::DocType(_)) => {
                return Err(FileStorageError(
                    "S3 bucket versioning response is invalid".into(),
                ));
            }
            Ok(Event::CData(_) | Event::GeneralRef(_)) => {
                return Err(FileStorageError(
                    "S3 bucket versioning response is invalid".into(),
                ));
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => {
                return Err(FileStorageError(
                    "S3 bucket versioning response is invalid".into(),
                ));
            }
        }
        buffer.clear();
    }

    if !root_seen
        || !root_complete
        || depth != 0
        || status_depth.is_some()
        || mfa_delete_depth.is_some()
    {
        return Err(FileStorageError(
            "S3 bucket versioning response is invalid".into(),
        ));
    }
    match (status_seen, status_text.trim()) {
        (false, "") => Ok(S3BucketVersioningStatus::Unversioned),
        (true, "Enabled") => Ok(S3BucketVersioningStatus::Enabled),
        (true, "Suspended") => Ok(S3BucketVersioningStatus::Suspended),
        _ => Err(FileStorageError(
            "S3 bucket versioning response is invalid".into(),
        )),
    }
}

fn parse_s3_error_code(body: &[u8]) -> Option<String> {
    let mut reader = XmlReader::from_reader(io::Cursor::new(body));
    reader.config_mut().trim_text(true);
    let mut buffer = Vec::new();
    let mut stack = Vec::<Vec<u8>>::new();
    let mut root_seen = false;
    let mut code = None::<String>;
    loop {
        match reader.read_event_into(&mut buffer).ok()? {
            Event::Start(event) => {
                let name = event.local_name().as_ref().to_vec();
                if stack.is_empty() {
                    if root_seen || name != b"Error" {
                        return None;
                    }
                    root_seen = true;
                } else if stack.len() == 1
                    && stack[0].as_slice() == b"Error"
                    && name.as_slice() == b"Code"
                {
                    if code.is_some() {
                        return None;
                    }
                    code = Some(String::new());
                }
                stack.push(name);
            }
            Event::Empty(event) => {
                let name = event.local_name().as_ref().to_vec();
                if stack.is_empty() {
                    if root_seen || name != b"Error" {
                        return None;
                    }
                    root_seen = true;
                } else if stack.len() == 1
                    && stack[0].as_slice() == b"Error"
                    && name.as_slice() == b"Code"
                    && code.replace(String::new()).is_some()
                {
                    return None;
                }
            }
            Event::Text(event) => {
                let text = event.decode().ok()?;
                if stack.len() == 2
                    && stack[0].as_slice() == b"Error"
                    && stack[1].as_slice() == b"Code"
                {
                    code.as_mut()?.push_str(text.as_ref());
                } else if (stack.is_empty()
                    || (stack.len() == 1 && stack[0].as_slice() == b"Error"))
                    && !text.trim().is_empty()
                {
                    return None;
                }
            }
            Event::End(_) => {
                stack.pop()?;
            }
            Event::DocType(_) | Event::CData(_) | Event::GeneralRef(_) => return None,
            Event::Eof => break,
            _ => {}
        }
        buffer.clear();
    }
    if !root_seen || !stack.is_empty() {
        return None;
    }
    code.map(|code| code.trim().to_owned())
}

fn parse_s3_object_lock_status(body: &[u8]) -> Result<S3ObjectLockStatus, FileStorageError> {
    let invalid = || FileStorageError("S3 bucket Object Lock response is invalid".into());
    let mut reader = XmlReader::from_reader(io::Cursor::new(body));
    reader.config_mut().trim_text(true);
    let mut buffer = Vec::new();
    let mut stack = Vec::<Vec<u8>>::new();
    let mut root_seen = false;
    let mut root_complete = false;
    let mut fields = S3ObjectLockXmlFields::default();

    loop {
        match reader.read_event_into(&mut buffer) {
            Ok(Event::Start(event)) => {
                let name = event.local_name().as_ref().to_vec();
                if stack.is_empty() {
                    if root_seen || name != b"ObjectLockConfiguration" {
                        return Err(invalid());
                    }
                    root_seen = true;
                } else {
                    if root_complete || !valid_object_lock_child(&stack, &name) {
                        return Err(invalid());
                    }
                    fields.add_child(&stack, &name)?;
                }
                stack.push(name);
            }
            Ok(Event::Empty(event)) => {
                let name = event.local_name().as_ref().to_vec();
                if stack.is_empty() {
                    if root_seen || name != b"ObjectLockConfiguration" {
                        return Err(invalid());
                    }
                    root_seen = true;
                    root_complete = true;
                } else {
                    if root_complete || !valid_object_lock_child(&stack, &name) {
                        return Err(invalid());
                    }
                    fields.add_child(&stack, &name)?;
                }
            }
            Ok(Event::Text(event)) => {
                let text = event.decode().map_err(|_| invalid())?;
                fields.append_text(&stack, &text)?;
            }
            Ok(Event::End(_)) => {
                stack.pop().ok_or_else(invalid)?;
                if stack.is_empty() {
                    root_complete = true;
                }
            }
            Ok(Event::DocType(_) | Event::CData(_) | Event::GeneralRef(_)) => {
                return Err(invalid());
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => return Err(invalid()),
        }
        buffer.clear();
    }

    if !root_seen
        || !root_complete
        || !stack.is_empty()
        || fields.enabled.as_deref() != Some("Enabled")
    {
        return Err(invalid());
    }
    let default_retention = if fields.default_retention_seen {
        let mode = match fields.mode.as_deref() {
            Some("GOVERNANCE") => S3RetentionMode::Governance,
            Some("COMPLIANCE") => S3RetentionMode::Compliance,
            _ => return Err(invalid()),
        };
        let period = match (fields.days.as_deref(), fields.years.as_deref()) {
            (Some(value), None) => S3RetentionPeriod::Days(
                value
                    .parse::<u32>()
                    .ok()
                    .filter(|value| *value > 0)
                    .ok_or_else(invalid)?,
            ),
            (None, Some(value)) => S3RetentionPeriod::Years(
                value
                    .parse::<u32>()
                    .ok()
                    .filter(|value| *value > 0)
                    .ok_or_else(invalid)?,
            ),
            _ => return Err(invalid()),
        };
        Some(S3DefaultRetention { mode, period })
    } else {
        if fields.mode.is_some() || fields.days.is_some() || fields.years.is_some() {
            return Err(invalid());
        }
        None
    };
    Ok(S3ObjectLockStatus::Enabled { default_retention })
}

#[derive(Clone, Copy)]
enum ObjectLockTextField {
    Enabled,
    Mode,
    Days,
    Years,
}

#[derive(Default)]
struct S3ObjectLockXmlFields {
    enabled: Option<String>,
    rule_seen: bool,
    default_retention_seen: bool,
    mode: Option<String>,
    days: Option<String>,
    years: Option<String>,
}

impl S3ObjectLockXmlFields {
    fn add_child(&mut self, stack: &[Vec<u8>], name: &[u8]) -> Result<(), FileStorageError> {
        let invalid = || FileStorageError("S3 bucket Object Lock response is invalid".into());
        let field = match stack {
            [root] if root.as_slice() == b"ObjectLockConfiguration" => match name {
                b"ObjectLockEnabled" => Some(&mut self.enabled),
                b"Rule" if !self.rule_seen => {
                    self.rule_seen = true;
                    None
                }
                b"Rule" => return Err(invalid()),
                _ => return Err(invalid()),
            },
            [root, rule]
                if root.as_slice() == b"ObjectLockConfiguration" && rule.as_slice() == b"Rule" =>
            {
                match name {
                    b"DefaultRetention" if !self.default_retention_seen => {
                        self.default_retention_seen = true;
                        None
                    }
                    b"DefaultRetention" => return Err(invalid()),
                    _ => return Err(invalid()),
                }
            }
            [root, rule, retention]
                if root.as_slice() == b"ObjectLockConfiguration"
                    && rule.as_slice() == b"Rule"
                    && retention.as_slice() == b"DefaultRetention" =>
            {
                match name {
                    b"Mode" => Some(&mut self.mode),
                    b"Days" => Some(&mut self.days),
                    b"Years" => Some(&mut self.years),
                    _ => return Err(invalid()),
                }
            }
            _ => return Err(invalid()),
        };
        if let Some(field) = field {
            if field.is_some() {
                return Err(invalid());
            }
            *field = Some(String::new());
        }
        Ok(())
    }

    fn append_text(&mut self, stack: &[Vec<u8>], text: &str) -> Result<(), FileStorageError> {
        let invalid = || FileStorageError("S3 bucket Object Lock response is invalid".into());
        let field = match object_lock_text_field(stack) {
            Some(ObjectLockTextField::Enabled) => self.enabled.as_mut(),
            Some(ObjectLockTextField::Mode) => self.mode.as_mut(),
            Some(ObjectLockTextField::Days) => self.days.as_mut(),
            Some(ObjectLockTextField::Years) => self.years.as_mut(),
            None if text.trim().is_empty() => return Ok(()),
            None => return Err(invalid()),
        }
        .ok_or_else(invalid)?;
        field.push_str(text);
        Ok(())
    }
}

fn valid_object_lock_child(stack: &[Vec<u8>], name: &[u8]) -> bool {
    match stack {
        [root] if root.as_slice() == b"ObjectLockConfiguration" => {
            name == b"ObjectLockEnabled" || name == b"Rule"
        }
        [root, rule]
            if root.as_slice() == b"ObjectLockConfiguration" && rule.as_slice() == b"Rule" =>
        {
            name == b"DefaultRetention"
        }
        [root, rule, retention]
            if root.as_slice() == b"ObjectLockConfiguration"
                && rule.as_slice() == b"Rule"
                && retention.as_slice() == b"DefaultRetention" =>
        {
            name == b"Mode" || name == b"Days" || name == b"Years"
        }
        _ => false,
    }
}

fn object_lock_text_field(stack: &[Vec<u8>]) -> Option<ObjectLockTextField> {
    match stack {
        [root, field]
            if root.as_slice() == b"ObjectLockConfiguration"
                && field.as_slice() == b"ObjectLockEnabled" =>
        {
            Some(ObjectLockTextField::Enabled)
        }
        [root, rule, retention, field]
            if root.as_slice() == b"ObjectLockConfiguration"
                && rule.as_slice() == b"Rule"
                && retention.as_slice() == b"DefaultRetention" =>
        {
            match field.as_slice() {
                b"Mode" => Some(ObjectLockTextField::Mode),
                b"Days" => Some(ObjectLockTextField::Days),
                b"Years" => Some(ObjectLockTextField::Years),
                _ => None,
            }
        }
        _ => None,
    }
}

impl FileStorageBackend for S3StorageBackend {
    fn capabilities(&self) -> FileStorageCapabilities {
        FileStorageCapabilities {
            metadata: true,
            streaming_reads: true,
            streaming_writes: true,
            listing: true,
            deletion: true,
            versioning: true,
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
    ) -> Result<super::FileStoragePage, FileStorageError> {
        self.list_file_metadata(tenant_id, after_file_ref, limit, max_size_bytes)
    }

    fn list_file_versions(
        &self,
        tenant_id: i64,
        file_ref: &str,
        after: Option<&str>,
        limit: usize,
    ) -> Result<S3FileVersionPage, FileStorageError> {
        S3StorageBackend::list_file_versions(self, tenant_id, file_ref, after, limit)
    }

    fn current_file_object_version(
        &self,
        tenant_id: i64,
        file_ref: &str,
        object: S3FileObjectKind,
    ) -> Result<String, FileStorageError> {
        S3StorageBackend::current_file_object_version(self, tenant_id, file_ref, object)
    }

    fn file_object_lock_status(
        &self,
        tenant_id: i64,
        file_ref: &str,
        object: S3FileObjectKind,
        version_id: &str,
    ) -> Result<S3ObjectVersionLockStatus, FileStorageError> {
        S3StorageBackend::file_object_lock_status(self, tenant_id, file_ref, object, version_id)
    }

    fn set_file_object_retention(
        &self,
        tenant_id: i64,
        file_ref: &str,
        object: S3FileObjectKind,
        version_id: &str,
        retention: S3ObjectRetention,
    ) -> Result<S3ObjectRetention, FileStorageError> {
        S3StorageBackend::set_file_object_retention(
            self, tenant_id, file_ref, object, version_id, retention,
        )
    }

    fn set_file_object_legal_hold(
        &self,
        tenant_id: i64,
        file_ref: &str,
        object: S3FileObjectKind,
        version_id: &str,
        enabled: bool,
    ) -> Result<bool, FileStorageError> {
        S3StorageBackend::set_file_object_legal_hold(
            self, tenant_id, file_ref, object, version_id, enabled,
        )
    }

    fn restore_file_version(
        &self,
        tenant_id: i64,
        file_ref: &str,
        content_version_id: &str,
        manifest_version_id: &str,
        max_size_bytes: u64,
    ) -> Result<StoredFile, FileStorageError> {
        S3StorageBackend::restore_file_version(
            self,
            tenant_id,
            file_ref,
            content_version_id,
            manifest_version_id,
            max_size_bytes,
        )
    }

    fn stage_upload(
        &self,
        tenant_id: i64,
        reader: &mut dyn Read,
        max_size_bytes: u64,
        allowed_types: &[String],
    ) -> Result<Box<dyn StagedFileUpload>, FileStorageError> {
        if tenant_id < 0 || max_size_bytes == 0 || max_size_bytes > MAX_UPLOAD_BYTES {
            return Err(FileStorageError(
                "upload tenant or size limit is invalid".into(),
            ));
        }
        let mut prefix = [0_u8; 8];
        let mut prefix_len = 0;
        while prefix_len < prefix.len() {
            let count = reader
                .read(&mut prefix[prefix_len..])
                .map_err(|_| FileStorageError("upload stream could not be read".into()))?;
            if count == 0 {
                break;
            }
            prefix_len += count;
        }
        let media_type = detect_media_type(&prefix[..prefix_len]).ok_or_else(|| {
            FileStorageError("uploaded content is not a supported PDF, PNG, or JPEG file".into())
        })?;
        if !allowed_types
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(media_type))
        {
            return Err(FileStorageError(format!(
                "detected media type `{media_type}` is not allowed for this field"
            )));
        }
        if prefix_len == 0 || prefix_len as u64 > max_size_bytes {
            return Err(FileStorageError(
                "upload is empty or exceeds its declared size limit".into(),
            ));
        }
        let file_ref = random_uuid()?;
        let staging_path = self.object_path(tenant_id, &file_ref, true, false)?;
        let mut upload = self
            .runtime
            .block_on(
                self.store
                    .put_multipart_opts(&staging_path, PutMultipartOptions::default()),
            )
            .map_err(|_| FileStorageError("S3 multipart upload could not be started".into()))?;
        let uploaded = self.runtime.block_on(async {
            let mut size_bytes = prefix_len as u64;
            let mut digest = Sha256::new();
            digest.update(&prefix[..prefix_len]);
            let mut chunk = Vec::with_capacity(S3_PART_SIZE);
            chunk.extend_from_slice(&prefix[..prefix_len]);
            let mut end_of_stream = false;
            while !end_of_stream {
                while chunk.len() < S3_PART_SIZE {
                    let remaining = max_size_bytes.saturating_sub(size_bytes);
                    let read_limit = (S3_PART_SIZE - chunk.len()).min(remaining as usize + 1);
                    let mut buffer = vec![0_u8; read_limit.clamp(1, 64 * 1024)];
                    let count = reader
                        .read(&mut buffer)
                        .map_err(|_| FileStorageError("upload stream could not be read".into()))?;
                    if count == 0 {
                        end_of_stream = true;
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
                    digest.update(&buffer[..count]);
                    chunk.extend_from_slice(&buffer[..count]);
                }
                if !chunk.is_empty() {
                    let part = std::mem::replace(&mut chunk, Vec::with_capacity(S3_PART_SIZE));
                    upload
                        .put_part(part.into())
                        .await
                        .map_err(|_| FileStorageError("S3 multipart upload failed".into()))?;
                }
            }
            let sha256 = format!("{:x}", digest.finalize());
            Ok::<_, FileStorageError>((size_bytes, sha256))
        });
        let (size_bytes, sha256) = match uploaded {
            Ok(metadata) => metadata,
            Err(error) => {
                let _ = self.runtime.block_on(upload.abort());
                let _ = self.runtime.block_on(self.store.delete(&staging_path));
                return Err(error);
            }
        };
        if let Err(_error) = self.runtime.block_on(upload.complete()) {
            let _ = self.runtime.block_on(upload.abort());
            let _ = self.runtime.block_on(self.store.delete(&staging_path));
            return Err(FileStorageError(
                "S3 multipart upload could not complete".into(),
            ));
        }
        let metadata = StoredFile {
            file_ref: file_ref.clone(),
            tenant_id,
            media_type,
            size_bytes,
            sha256,
        };
        Ok(Box::new(S3StagedUpload {
            store: Arc::clone(&self.store),
            runtime: Arc::clone(&self.runtime),
            staging_path: Some(staging_path),
            final_path: self.object_path(tenant_id, &file_ref, false, false)?,
            manifest_path: self.object_path(tenant_id, &file_ref, false, true)?,
            metadata,
        }))
    }

    fn open_verified_upload(
        &self,
        tenant_id: i64,
        file_ref: &str,
        max_size_bytes: u64,
    ) -> Result<Box<dyn VerifiedFileStream>, FileStorageError> {
        let metadata = self.read_file_metadata(tenant_id, file_ref, max_size_bytes)?;
        let object_path = self.object_path(tenant_id, file_ref, false, false)?;
        let object_meta = self
            .runtime
            .block_on(self.store.head(&object_path))
            .map_err(|_| FileStorageError("stored file is unavailable".into()))?;
        if object_meta.size != metadata.size_bytes {
            return Err(FileStorageError("stored file size is invalid".into()));
        }
        let object = self
            .runtime
            .block_on(self.store.get_opts(
                &object_path,
                GetOptions {
                    version: object_meta.version.clone(),
                    ..GetOptions::default()
                },
            ))
            .map_err(|_| FileStorageError("stored file is unavailable".into()))?;
        if object.meta.size != metadata.size_bytes || object.meta.version != object_meta.version {
            return Err(FileStorageError("stored file size is invalid".into()));
        }
        let temp_path = std::env::temp_dir().join(format!(
            ".zelyra-s3-verified-{}-{}.tmp",
            std::process::id(),
            random_uuid()?
        ));
        let mut spool = create_private_file(&temp_path).map_err(|_| {
            FileStorageError("verified S3 download could not be staged locally".into())
        })?;
        let streamed = self.runtime.block_on(async {
            let mut size = 0_u64;
            let mut digest = Sha256::new();
            let mut prefix = Vec::with_capacity(8);
            let mut stream = object.into_stream();
            while let Some(chunk) = stream
                .try_next()
                .await
                .map_err(|_| FileStorageError("stored file is unavailable".into()))?
            {
                size = size
                    .checked_add(chunk.len() as u64)
                    .ok_or_else(|| FileStorageError("stored file size is invalid".into()))?;
                if size > metadata.size_bytes {
                    return Err(FileStorageError("stored file size is invalid".into()));
                }
                let prefix_len = 8_usize.saturating_sub(prefix.len()).min(chunk.len());
                prefix.extend_from_slice(&chunk[..prefix_len]);
                digest.update(&chunk);
                spool.write_all(&chunk).map_err(|_| {
                    FileStorageError("verified S3 download could not be staged locally".into())
                })?;
            }
            if size != metadata.size_bytes {
                return Err(FileStorageError("stored file size is invalid".into()));
            }
            Ok::<_, FileStorageError>((format!("{:x}", digest.finalize()), prefix))
        });
        let (actual_sha256, prefix) = match streamed {
            Ok(result) => result,
            Err(error) => {
                drop(spool);
                let _ = std::fs::remove_file(&temp_path);
                return Err(error);
            }
        };
        if !super::constant_time_hex_eq(&actual_sha256, &metadata.sha256)
            || detect_media_type(&prefix) != Some(metadata.media_type)
        {
            drop(spool);
            let _ = std::fs::remove_file(&temp_path);
            return Err(FileStorageError(
                "stored file content does not match its manifest".into(),
            ));
        }
        if spool.sync_all().is_err() {
            drop(spool);
            let _ = std::fs::remove_file(&temp_path);
            return Err(FileStorageError(
                "verified S3 download could not be staged locally".into(),
            ));
        }
        drop(spool);
        let file = match open_private_file(&temp_path) {
            Ok(file) => file,
            Err(_) => {
                let _ = std::fs::remove_file(&temp_path);
                return Err(FileStorageError(
                    "verified S3 download could not be opened".into(),
                ));
            }
        };
        Ok(Box::new(VerifiedS3File {
            metadata,
            file: Some(file),
            temp_path: Some(temp_path),
        }))
    }

    fn remove_upload(&self, tenant_id: i64, file_ref: &str) -> Result<(), FileStorageError> {
        self.ensure_file_ref_is_not_locked(tenant_id, file_ref)?;
        let manifest_path = self.object_path(tenant_id, file_ref, false, true)?;
        let object_path = self.object_path(tenant_id, file_ref, false, false)?;
        self.runtime
            .block_on(self.store.delete(&manifest_path))
            .map_err(|_| FileStorageError("stored file manifest could not be removed".into()))?;
        self.runtime
            .block_on(self.store.delete(&object_path))
            .map_err(|_| FileStorageError("stored file could not be removed".into()))
    }
}

struct S3StagedUpload {
    store: Arc<dyn ObjectStore>,
    runtime: Arc<Runtime>,
    staging_path: Option<ObjectPath>,
    final_path: ObjectPath,
    manifest_path: ObjectPath,
    metadata: StoredFile,
}

impl fmt::Debug for S3StagedUpload {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("S3StagedUpload")
            .field("tenant_id", &self.metadata.tenant_id)
            .field("size_bytes", &self.metadata.size_bytes)
            .finish()
    }
}

impl StagedFileUpload for S3StagedUpload {
    fn metadata(&self) -> &StoredFile {
        &self.metadata
    }

    fn publish(self: Box<Self>) -> Result<StoredFile, FileStorageError> {
        let mut this = *self;
        let staging_path = this
            .staging_path
            .as_ref()
            .ok_or_else(|| FileStorageError("S3 staged upload is unavailable".into()))?;
        let result = this.runtime.block_on(async {
            this.store
                .copy(staging_path, &this.final_path)
                .await
                .map_err(|_| FileStorageError("S3 file publication failed".into()))?;
            let manifest = format!(
                "{}\n{}\n{}\n{}\n{}\n",
                this.metadata.file_ref,
                this.metadata.tenant_id,
                this.metadata.media_type,
                this.metadata.size_bytes,
                this.metadata.sha256
            );
            this.store
                .put(&this.manifest_path, manifest.into())
                .await
                .map_err(|_| FileStorageError("S3 file manifest publication failed".into()))?;
            Ok::<_, FileStorageError>(())
        });
        if let Err(error) = result {
            let manifest_cleanup = this
                .runtime
                .block_on(this.store.delete(&this.manifest_path));
            let object_cleanup = this.runtime.block_on(this.store.delete(&this.final_path));
            if manifest_cleanup.is_err() || object_cleanup.is_err() {
                eprintln!("zelyra web: failed S3 publication cleanup; operator review is required");
            }
            return Err(error);
        }
        if let Some(path) = this.staging_path.take() {
            if this.runtime.block_on(this.store.delete(&path)).is_err() {
                eprintln!("zelyra web: S3 staging cleanup failed; provider cleanup is required");
            }
        }
        Ok(this.metadata.clone())
    }
}

impl Drop for S3StagedUpload {
    fn drop(&mut self) {
        if let Some(path) = self.staging_path.take() {
            let store = Arc::clone(&self.store);
            self.runtime.spawn(async move {
                if store.delete(&path).await.is_err() {
                    eprintln!(
                        "zelyra web: S3 staging cleanup failed; provider cleanup is required"
                    );
                }
            });
        }
    }
}

struct VerifiedS3File {
    metadata: StoredFile,
    file: Option<File>,
    temp_path: Option<PathBuf>,
}

impl fmt::Debug for VerifiedS3File {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("VerifiedS3File")
            .field("tenant_id", &self.metadata.tenant_id)
            .field("size_bytes", &self.metadata.size_bytes)
            .finish()
    }
}

impl Read for VerifiedS3File {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.file
            .as_mut()
            .ok_or_else(|| io::Error::other("verified S3 download is closed"))?
            .read(output)
    }
}

impl Drop for VerifiedS3File {
    fn drop(&mut self) {
        drop(self.file.take());
        if let Some(path) = self.temp_path.take() {
            if let Err(error) = std::fs::remove_file(path) {
                if error.kind() != io::ErrorKind::NotFound {
                    eprintln!("zelyra web: verified S3 download cleanup failed");
                }
            }
        }
    }
}

impl VerifiedFileStream for VerifiedS3File {
    fn metadata(&self) -> &StoredFile {
        &self.metadata
    }
}

fn shared_runtime() -> Result<Arc<Runtime>, FileStorageError> {
    static RUNTIME: OnceLock<Result<Arc<Runtime>, ()>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("zelyra-storage-io")
                .enable_all()
                .build()
                .map(Arc::new)
                .map_err(|_| ())
        })
        .clone()
        .map_err(|_| FileStorageError("S3 async runtime could not be initialized".into()))
}

fn ensure_ring_crypto_provider() {
    static INSTALLATION: OnceLock<()> = OnceLock::new();
    INSTALLATION.get_or_init(|| {
        // The AWS S3 client enables aws-lc-rs while the rest of Zelyra uses
        // ring. Select Zelyra's established provider before a TLS client is built.
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

fn resolve_endpoint(host: &str, port: u16) -> Result<Vec<IpAddr>, FileStorageError> {
    if let Ok(address) = host.parse::<IpAddr>() {
        return Ok(vec![address]);
    }
    (host, port)
        .to_socket_addrs()
        .map(|addresses| addresses.map(|address| address.ip()).collect())
        .map_err(|_| FileStorageError("S3 endpoint DNS lookup failed".into()))
}

fn is_public_or_allowed_private(address: IpAddr) -> bool {
    if zelyra_runtime::is_public_ip(address) {
        return true;
    }
    match address {
        IpAddr::V4(ip) => ip.is_private() || ip.is_loopback(),
        IpAddr::V6(ip) => {
            if let Some(mapped) = ip.to_ipv4_mapped() {
                return is_public_or_allowed_private(IpAddr::V4(mapped));
            }
            let first_segment = ip.segments()[0];
            ip.is_loopback() || (first_segment & 0xfe00) == 0xfc00
        }
    }
}

fn valid_bucket_name(bucket: &str) -> bool {
    (3..=63).contains(&bucket.len())
        && bucket
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b".-".contains(&byte))
        && !bucket.starts_with(['.', '-'])
        && !bucket.ends_with(['.', '-'])
        && !bucket.contains("..")
}

fn validate_prefix(prefix: &str) -> Result<String, FileStorageError> {
    let segments = prefix.split('/').collect::<Vec<_>>();
    if prefix.is_empty()
        || segments.iter().any(|segment| {
            segment.is_empty()
                || *segment == "."
                || *segment == ".."
                || !segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
        })
    {
        return Err(FileStorageError("S3 object prefix is invalid".into()));
    }
    Ok(prefix.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use object_store::memory::InMemory;
    use std::collections::HashSet;
    use std::io::Cursor;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn s3_file_manifest_parser_binds_reference_tenant_and_size() {
        let file_ref = "550e8400-e29b-41d4-a716-446655440000";
        let sha256 = "a".repeat(64);
        let manifest = format!("{file_ref}\n17\napplication/pdf\n23\n{sha256}\n");
        let metadata = parse_s3_file_manifest(file_ref, 17, 100, manifest.as_bytes()).unwrap();
        assert_eq!(metadata.file_ref, file_ref);
        assert_eq!(metadata.tenant_id, 17);
        assert_eq!(metadata.media_type, "application/pdf");
        assert_eq!(metadata.size_bytes, 23);
        assert_eq!(metadata.sha256, sha256);
        assert!(parse_s3_file_manifest(file_ref, 18, 100, manifest.as_bytes()).is_err());
        assert!(parse_s3_file_manifest(file_ref, 17, 22, manifest.as_bytes()).is_err());
        assert!(parse_s3_file_manifest("../outside", 17, 100, manifest.as_bytes()).is_err());
    }

    #[test]
    fn s3_version_history_parser_binds_exact_file_ref_keys_and_cursor() {
        let content_key = "zelyra/tenants/29/550e8400-e29b-41d4-a716-446655440000";
        let manifest_key = format!("{content_key}.meta");
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><ListVersionsResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Name>test</Name><Prefix>{content_key}</Prefix><KeyMarker></KeyMarker><VersionIdMarker></VersionIdMarker><MaxKeys>2</MaxKeys><Version><Key>{content_key}</Key><VersionId>content-v2</VersionId><IsLatest>true</IsLatest><LastModified>2026-12-04T01:00:00.000Z</LastModified><ETag>&quot;hash&quot;</ETag><Size>23</Size><StorageClass>STANDARD</StorageClass><Owner><ID>ignored-owner</ID></Owner></Version><DeleteMarker><Key>{manifest_key}</Key><VersionId>manifest-delete</VersionId><IsLatest>true</IsLatest><LastModified>2026-12-04T01:01:00.000Z</LastModified></DeleteMarker><IsTruncated>true</IsTruncated><NextKeyMarker>{content_key}</NextKeyMarker><NextVersionIdMarker>content-v1</NextVersionIdMarker></ListVersionsResult>"
        );
        let page =
            parse_s3_version_list(xml.as_bytes(), content_key, &manifest_key, 2, None).unwrap();
        assert_eq!(page.versions.len(), 2);
        assert_eq!(page.versions[0].object, S3FileObjectKind::Content);
        assert_eq!(page.versions[0].version_id, "content-v2");
        assert_eq!(page.versions[0].size_bytes, Some(23));
        assert!(page.versions[0].is_latest);
        assert_eq!(page.versions[1].object, S3FileObjectKind::Manifest);
        assert_eq!(page.versions[1].version_id, "manifest-delete");
        assert_eq!(page.versions[1].size_bytes, None);
        assert!(page.versions[1].is_delete_marker);
        let cursor = page.next_cursor.expect("truncated page has a cursor");
        let cursor: S3VersionListCursor =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(cursor).expect("base64 cursor"))
                .expect("serialized cursor");
        assert_eq!(cursor.prefix, content_key);
        assert_eq!(cursor.key_marker, content_key);
        assert_eq!(cursor.version_id_marker, "content-v1");

        let foreign_key = xml.replace(
            &format!("<Key>{content_key}</Key>"),
            "<Key>zelyra/tenants/30/foreign</Key>",
        );
        assert!(
            parse_s3_version_list(foreign_key.as_bytes(), content_key, &manifest_key, 2, None)
                .is_err()
        );
        let too_many = format!(
            "<ListVersionsResult><Prefix>{content_key}</Prefix><IsTruncated>false</IsTruncated><Version><Key>{content_key}</Key><VersionId>v1</VersionId><IsLatest>true</IsLatest><LastModified>2026-12-04T01:00:00Z</LastModified><Size>1</Size></Version></ListVersionsResult>"
        );
        assert!(
            parse_s3_version_list(too_many.as_bytes(), content_key, &manifest_key, 0, None)
                .is_err()
        );
    }

    #[test]
    fn object_lock_decoders_and_retention_changes_are_strict() {
        let retention = parse_s3_object_retention(
            b"<Retention><Mode>COMPLIANCE</Mode><RetainUntilDate>2099-01-02T03:04:05Z</RetainUntilDate></Retention>",
        )
        .unwrap();
        assert_eq!(retention.mode, S3RetentionMode::Compliance);
        assert_eq!(
            retention.retain_until,
            DateTime::parse_from_rfc3339("2099-01-02T03:04:05Z")
                .unwrap()
                .with_timezone(&Utc)
        );
        assert!(parse_s3_object_retention(
            b"<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>bad</RetainUntilDate></Retention>"
        )
        .is_err());
        assert!(parse_s3_object_retention(
            b"<Retention><Mode>GOVERNANCE</Mode><Mode>COMPLIANCE</Mode><RetainUntilDate>2099-01-02T03:04:05Z</RetainUntilDate></Retention>"
        )
        .is_err());
        assert!(parse_s3_object_legal_hold(b"<LegalHold><Status>ON</Status></LegalHold>").unwrap());
        assert!(
            !parse_s3_object_legal_hold(b"<LegalHold><Status>OFF</Status></LegalHold>").unwrap()
        );
        assert!(
            parse_s3_object_legal_hold(b"<LegalHold><Status>MAYBE</Status></LegalHold>").is_err()
        );
        assert!(validate_object_version_id("null").is_err());
        assert!(validate_object_version_id("version\r\nforged").is_err());
        assert!(validate_object_version_id("opaque+version/1").is_ok());

        let later = S3ObjectRetention {
            mode: S3RetentionMode::Governance,
            retain_until: retention.retain_until + chrono::Duration::days(1),
        };
        assert!(validate_retention_transition(Some(&retention), &later).is_err());
        let stronger = S3ObjectRetention {
            mode: S3RetentionMode::Compliance,
            retain_until: retention.retain_until + chrono::Duration::days(1),
        };
        assert!(validate_retention_transition(Some(&retention), &stronger).is_ok());
        let compliance = S3ObjectRetention {
            mode: S3RetentionMode::Compliance,
            retain_until: retention.retain_until,
        };
        let weaker = S3ObjectRetention {
            mode: S3RetentionMode::Governance,
            retain_until: retention.retain_until + chrono::Duration::days(1),
        };
        assert!(validate_retention_transition(Some(&compliance), &weaker).is_err());

        assert!(object_version_is_protected(&S3ObjectVersionLockStatus {
            version_id: "version-1".into(),
            retention: Some(S3ObjectRetention {
                mode: S3RetentionMode::Governance,
                retain_until: Utc::now() + chrono::Duration::days(1),
            }),
            legal_hold: false,
        }));
        assert!(object_version_is_protected(&S3ObjectVersionLockStatus {
            version_id: "version-2".into(),
            retention: None,
            legal_hold: true,
        }));
        assert!(!object_version_is_protected(&S3ObjectVersionLockStatus {
            version_id: "version-3".into(),
            retention: Some(S3ObjectRetention {
                mode: S3RetentionMode::Compliance,
                retain_until: Utc::now() - chrono::Duration::days(1),
            }),
            legal_hold: false,
        }));
    }

    #[test]
    fn object_retention_update_is_version_pinned_signed_and_read_back() {
        fn read_request(stream: &mut std::net::TcpStream) -> String {
            let mut request = Vec::new();
            let mut chunk = [0_u8; 2048];
            let header_end = loop {
                if let Some(position) = request.windows(4).position(|window| window == b"\r\n\r\n")
                {
                    break position + 4;
                }
                let count = stream.read(&mut chunk).expect("read HTTP request headers");
                assert_ne!(count, 0, "request ended before HTTP headers");
                request.extend_from_slice(&chunk[..count]);
                assert!(request.len() < 16 * 1024, "request headers exceeded limit");
            };
            let headers = String::from_utf8_lossy(&request[..header_end]);
            let content_length = headers
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())
                        .flatten()
                })
                .unwrap_or(0);
            while request.len() < header_end + content_length {
                let count = stream.read(&mut chunk).expect("read HTTP request body");
                assert_ne!(count, 0, "request ended before its declared body");
                request.extend_from_slice(&chunk[..count]);
                assert!(request.len() < 16 * 1024, "request exceeded test limit");
            }
            String::from_utf8(request).expect("HTTP request is UTF-8")
        }

        fn header_value<'a>(request: &'a str, name: &str) -> Option<&'a str> {
            request.lines().find_map(|line| {
                let (header, value) = line.split_once(':')?;
                header.eq_ignore_ascii_case(name).then(|| value.trim())
            })
        }

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local S3 test endpoint");
        let endpoint_port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let responses: [(&str, &[u8]); 9] = [
                ("200 OK", b"<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>"),
                ("200 OK", b"<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>"),
                ("404 Not Found", b"<Error><Code>NoSuchObjectLockConfiguration</Code></Error>"),
                ("200 OK", b""),
                ("200 OK", b"<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>2099-01-02T03:04:05Z</RetainUntilDate></Retention>"),
                ("200 OK", b"<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>"),
                ("200 OK", b"<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>"),
                ("200 OK", b""),
                ("200 OK", b"<LegalHold><Status>ON</Status></LegalHold>"),
            ];
            let mut requests = Vec::new();
            for (status, body) in responses {
                let (mut connection, _) = listener.accept().expect("accept S3 request");
                let request = read_request(&mut connection);
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                connection
                    .write_all(response.as_bytes())
                    .and_then(|()| connection.write_all(body))
                    .expect("send S3 management response");
                requests.push(request);
            }
            requests
        });
        let file_ref = "4fa2c876-44de-4f20-9d8f-a41ad86442af";
        let endpoint = format!("http://127.0.0.1:{endpoint_port}");
        let backend: Arc<dyn FileStorageBackend> = Arc::new(
            S3StorageBackend::new(
                S3StorageConfig::new(
                    endpoint,
                    "us-east-1",
                    "test-bucket",
                    "test-access-key",
                    "test-secret-key",
                )
                .with_private_endpoint_access(true)
                .with_local_http(true),
            )
            .expect("configure isolated local S3 client"),
        );
        let requested = S3ObjectRetention {
            mode: S3RetentionMode::Governance,
            retain_until: DateTime::parse_from_rfc3339("2099-01-02T03:04:05Z")
                .unwrap()
                .with_timezone(&Utc),
        };
        assert_eq!(
            backend
                .set_file_object_retention(
                    7,
                    file_ref,
                    S3FileObjectKind::Content,
                    "opaque+version/1",
                    requested.clone(),
                )
                .unwrap(),
            requested
        );
        assert!(backend
            .set_file_object_legal_hold(
                7,
                file_ref,
                S3FileObjectKind::Content,
                "opaque+version/1",
                true,
            )
            .unwrap());

        let requests = server.join().expect("local S3 server completed");
        assert_eq!(requests.len(), 9);
        assert!(requests[0].starts_with("GET /test-bucket/?"));
        assert!(requests[1].starts_with("GET /test-bucket/?"));
        assert!(requests[2].starts_with("GET /test-bucket/zelyra/tenants/7/"));
        assert!(requests[3].starts_with("PUT /test-bucket/zelyra/tenants/7/"));
        assert!(requests[4].starts_with("GET /test-bucket/zelyra/tenants/7/"));
        for request in requests[2..5].iter().chain(&requests[7..9]) {
            assert!(request.contains("versionId=opaque%2Bversion%2F1"));
            assert!(request.contains("X-Amz-Algorithm=AWS4-HMAC-SHA256"));
        }
        for request in &requests[2..5] {
            assert!(request.contains("retention"));
        }
        for request in &requests[7..9] {
            assert!(request.contains("legal-hold"));
        }
        let put_request = &requests[3];
        let expected_body = "<Retention xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Mode>GOVERNANCE</Mode><RetainUntilDate>2099-01-02T03:04:05Z</RetainUntilDate></Retention>";
        let expected_retention_md5 = BASE64.encode(Md5::digest(expected_body));
        assert_eq!(
            header_value(put_request, "content-md5"),
            Some(expected_retention_md5.as_str())
        );
        assert!(!put_request
            .to_ascii_lowercase()
            .contains("x-amz-bypass-governance-retention"));
        assert!(put_request.ends_with(expected_body));
        let hold_request = &requests[7];
        let expected_hold_body = "<LegalHold xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Status>ON</Status></LegalHold>";
        let expected_hold_md5 = BASE64.encode(Md5::digest(expected_hold_body));
        assert_eq!(
            header_value(hold_request, "content-md5"),
            Some(expected_hold_md5.as_str())
        );
        assert!(hold_request.ends_with(expected_hold_body));
    }

    #[test]
    fn s3_remove_rejects_active_retention_before_creating_a_delete_marker() {
        fn read_request(stream: &mut std::net::TcpStream) -> String {
            let mut request = Vec::new();
            let mut chunk = [0_u8; 2048];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                let count = stream.read(&mut chunk).expect("read HTTP request");
                assert_ne!(count, 0, "request ended before HTTP headers");
                request.extend_from_slice(&chunk[..count]);
                assert!(request.len() < 16 * 1024, "request headers exceeded limit");
            }
            String::from_utf8(request).expect("HTTP request is UTF-8")
        }

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local S3 test endpoint");
        let endpoint_port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let mut requests = Vec::new();
            for _ in 0..8 {
                let (mut connection, _) = listener.accept().expect("accept S3 request");
                let request = read_request(&mut connection);
                let request_line = request.lines().next().unwrap_or_default();
                let (status, body, extra_headers) = if request_line.contains("object-lock=") {
                    (
                        "200 OK",
                        b"<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>"
                            .as_slice(),
                        "Content-Type: application/xml\r\n",
                    )
                } else if request_line.contains("versioning=") {
                    (
                        "200 OK",
                        b"<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>"
                            .as_slice(),
                        "Content-Type: application/xml\r\n",
                    )
                } else if request_line.starts_with("HEAD ") {
                    ("200 OK", b"".as_slice(), "x-amz-version-id: locked-v1\r\n")
                } else if request_line.contains("retention") && request_line.contains(".meta") {
                    (
                        "404 Not Found",
                        b"<Error><Code>NoSuchObjectLockConfiguration</Code></Error>".as_slice(),
                        "Content-Type: application/xml\r\n",
                    )
                } else if request_line.contains("retention") {
                    (
                        "200 OK",
                        b"<Retention><Mode>COMPLIANCE</Mode><RetainUntilDate>2099-01-02T03:04:05Z</RetainUntilDate></Retention>"
                            .as_slice(),
                        "Content-Type: application/xml\r\n",
                    )
                } else if request_line.contains("legal-hold") {
                    (
                        "200 OK",
                        b"<LegalHold><Status>OFF</Status></LegalHold>".as_slice(),
                        "Content-Type: application/xml\r\n",
                    )
                } else {
                    (
                        "400 Bad Request",
                        b"<Error><Code>UnexpectedRequest</Code></Error>".as_slice(),
                        "Content-Type: application/xml\r\n",
                    )
                };
                let response = format!(
                    "HTTP/1.1 {status}\r\n{extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                connection
                    .write_all(response.as_bytes())
                    .and_then(|()| connection.write_all(body))
                    .expect("send S3 response");
                requests.push(request);
            }
            requests
        });
        let endpoint = format!("http://127.0.0.1:{endpoint_port}");
        let backend = S3StorageBackend::new(
            S3StorageConfig::new(
                endpoint,
                "us-east-1",
                "test-bucket",
                "test-access-key",
                "test-secret-key",
            )
            .with_private_endpoint_access(true)
            .with_local_http(true),
        )
        .expect("configure isolated local S3 client");

        let result = backend.remove_upload(7, "4fa2c876-44de-4f20-9d8f-a41ad86442af");
        let requests = server.join().expect("local S3 lock server completed");
        let error = result.expect_err("active Compliance retention must prevent logical deletion");
        assert!(
            error.to_string().contains("active Object Lock"),
            "{error}; requests: {:?}",
            requests
                .iter()
                .map(|request| request.lines().next())
                .collect::<Vec<_>>()
        );
        assert_eq!(requests.len(), 8);
        assert_eq!(
            requests
                .iter()
                .filter(|request| request.starts_with("HEAD "))
                .count(),
            2
        );
        assert!(requests
            .iter()
            .any(|request| { request.contains("retention") && request.contains(".meta") }));
        assert!(requests
            .iter()
            .any(|request| { request.contains("retention") && !request.contains(".meta") }));
        assert!(requests
            .iter()
            .all(|request| !request.starts_with("DELETE ")));
    }

    #[test]
    fn configured_endpoint_dns_is_pinned_and_host_bound() {
        let resolver = PinnedEndpointResolver {
            host: "storage.example.test".into(),
            addresses: vec!["192.0.2.10".parse().unwrap()],
        };
        let runtime = shared_runtime().expect("storage runtime");
        assert!(runtime
            .block_on(resolver.resolve("storage.example.test"))
            .is_ok());
        assert!(runtime
            .block_on(resolver.resolve("attacker.example.test"))
            .is_err());
    }

    #[test]
    fn bucket_versioning_status_parser_accepts_only_known_states() {
        assert_eq!(
            parse_s3_bucket_versioning_status(
                br#"<VersioningConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Status>Enabled</Status></VersioningConfiguration>"#
            )
            .unwrap(),
            S3BucketVersioningStatus::Enabled
        );
        assert_eq!(
            parse_s3_bucket_versioning_status(
                br#"<VersioningConfiguration><Status>Suspended</Status><MfaDelete>Disabled</MfaDelete></VersioningConfiguration>"#
            )
            .unwrap(),
            S3BucketVersioningStatus::Suspended
        );
        assert_eq!(
            parse_s3_bucket_versioning_status(b"<VersioningConfiguration/>").unwrap(),
            S3BucketVersioningStatus::Unversioned
        );
        assert_eq!(
            parse_s3_bucket_versioning_status(
                b"<VersioningConfiguration></VersioningConfiguration>"
            )
            .unwrap(),
            S3BucketVersioningStatus::Unversioned
        );
        for invalid in [
            b"<Other><Status>Enabled</Status></Other>".as_slice(),
            b"<VersioningConfiguration><Status>unknown</Status></VersioningConfiguration>",
            b"<VersioningConfiguration><Status/></VersioningConfiguration>",
            b"<VersioningConfiguration><Status>Enabled</Status><Status>Suspended</Status></VersioningConfiguration>",
            b"<VersioningConfiguration/>trailing text",
            b"<!DOCTYPE x [<!ENTITY x SYSTEM 'file:///etc/passwd'>]><VersioningConfiguration><Status>&x;</Status></VersioningConfiguration>",
        ] {
            assert!(parse_s3_bucket_versioning_status(invalid).is_err());
        }
    }

    #[test]
    fn object_lock_status_parser_requires_a_confirmed_configuration() {
        assert_eq!(
            parse_s3_object_lock_status(
                br#"<ObjectLockConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>"#
            )
            .unwrap(),
            S3ObjectLockStatus::Enabled {
                default_retention: None
            }
        );
        assert_eq!(
            parse_s3_object_lock_status(
                b"<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>GOVERNANCE</Mode><Days>30</Days></DefaultRetention></Rule></ObjectLockConfiguration>"
            )
            .unwrap(),
            S3ObjectLockStatus::Enabled {
                default_retention: Some(S3DefaultRetention {
                    mode: S3RetentionMode::Governance,
                    period: S3RetentionPeriod::Days(30),
                })
            }
        );
        assert_eq!(
            parse_s3_object_lock_status(
                b"<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>COMPLIANCE</Mode><Years>2</Years></DefaultRetention></Rule></ObjectLockConfiguration>"
            )
            .unwrap(),
            S3ObjectLockStatus::Enabled {
                default_retention: Some(S3DefaultRetention {
                    mode: S3RetentionMode::Compliance,
                    period: S3RetentionPeriod::Years(2),
                })
            }
        );
        assert_eq!(
            parse_s3_object_lock_response(
                404,
                b"<Error><Code>ObjectLockConfigurationNotFoundError</Code><Message>No configuration</Message></Error>"
            )
            .unwrap(),
            S3ObjectLockStatus::NotEnabled
        );
        assert_eq!(
            parse_s3_object_lock_response(501, b"unsupported").unwrap(),
            S3ObjectLockStatus::Unsupported
        );
        for invalid in [
            b"<ObjectLockConfiguration/>".as_slice(),
            b"<ObjectLockConfiguration><ObjectLockEnabled>Disabled</ObjectLockEnabled></ObjectLockConfiguration>",
            b"<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>UNKNOWN</Mode><Days>30</Days></DefaultRetention></Rule></ObjectLockConfiguration>",
            b"<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>GOVERNANCE</Mode><Days>0</Days></DefaultRetention></Rule></ObjectLockConfiguration>",
            b"<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>GOVERNANCE</Mode><Days>30</Days><Years>1</Years></DefaultRetention></Rule></ObjectLockConfiguration>",
        ] {
            assert!(parse_s3_object_lock_status(invalid).is_err());
        }
        assert!(
            parse_s3_object_lock_response(404, b"<Error><Code>NoSuchBucket</Code></Error>")
                .is_err()
        );
        assert!(parse_s3_error_code(
            b"<Error><Code>ObjectLockConfigurationNotFoundError</Code></Error>trailing"
        )
        .is_none());
        assert!(parse_s3_object_lock_response(403, b"<Error/>").is_err());
    }

    #[test]
    fn bucket_versioning_status_uses_a_signed_read_only_request() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local S3 test endpoint");
        let endpoint_port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let mut requests = Vec::new();
            for _ in 0..2 {
                let (mut connection, _) = listener.accept().expect("accept S3 request");
                let mut request = Vec::new();
                let mut chunk = [0_u8; 1024];
                while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                    let count = connection.read(&mut chunk).expect("read HTTP request");
                    assert_ne!(count, 0, "request ended before HTTP headers");
                    request.extend_from_slice(&chunk[..count]);
                    assert!(request.len() < 16 * 1024, "request headers exceeded limit");
                }
                let request = String::from_utf8(request).expect("HTTP request is ASCII/UTF-8");
                let body: &[u8] = if request
                    .lines()
                    .next()
                    .is_some_and(|line| line.contains("object-lock="))
                {
                    b"<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>GOVERNANCE</Mode><Days>7</Days></DefaultRetention></Rule></ObjectLockConfiguration>"
                } else {
                    b"<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>"
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                connection
                    .write_all(response.as_bytes())
                    .and_then(|()| connection.write_all(body))
                    .expect("send S3 management response");
                requests.push(request);
            }
            requests
        });
        let endpoint = format!("http://127.0.0.1:{endpoint_port}");
        let backend = S3StorageBackend::new(
            S3StorageConfig::new(
                endpoint,
                "us-east-1",
                "test-bucket",
                "test-access-key",
                "test-secret-key",
            )
            .with_private_endpoint_access(true)
            .with_local_http(true),
        )
        .expect("configure isolated local S3 client");

        assert_eq!(
            backend.bucket_versioning_status().unwrap(),
            S3BucketVersioningStatus::Enabled
        );
        assert_eq!(
            backend.bucket_object_lock_status().unwrap(),
            S3ObjectLockStatus::Enabled {
                default_retention: Some(S3DefaultRetention {
                    mode: S3RetentionMode::Governance,
                    period: S3RetentionPeriod::Days(7),
                })
            }
        );
        let requests = server.join().expect("local S3 server completed");
        for (request, subresource) in requests.iter().zip(["versioning=", "object-lock="]) {
            let request_line = request.lines().next().expect("HTTP request line");
            assert!(request_line.starts_with("GET /test-bucket/?"));
            assert!(request_line.contains(subresource));
            assert!(request_line.contains("X-Amz-Algorithm=AWS4-HMAC-SHA256"));
        }
    }

    #[test]
    fn s3_version_history_uses_a_tenant_bound_signed_cursor() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local S3 test endpoint");
        let endpoint_port = listener.local_addr().unwrap().port();
        let file_ref = "550e8400-e29b-41d4-a716-446655440000";
        let content_key = format!("zelyra/tenants/29/{file_ref}");
        let manifest_key = format!("{content_key}.meta");
        let pages = [
            format!(
                "<ListVersionsResult><Prefix>{content_key}</Prefix><Version><Key>{content_key}</Key><VersionId>content-v2</VersionId><IsLatest>true</IsLatest><LastModified>2026-12-04T01:00:00Z</LastModified><Size>23</Size></Version><IsTruncated>true</IsTruncated><NextKeyMarker>{content_key}</NextKeyMarker><NextVersionIdMarker>content-v1</NextVersionIdMarker></ListVersionsResult>"
            ),
            format!(
                "<ListVersionsResult><Prefix>{content_key}</Prefix><Version><Key>{manifest_key}</Key><VersionId>manifest-v1</VersionId><IsLatest>true</IsLatest><LastModified>2026-12-04T01:01:00Z</LastModified><Size>128</Size></Version><IsTruncated>false</IsTruncated></ListVersionsResult>"
            ),
        ];
        let server = thread::spawn(move || {
            let mut requests = Vec::new();
            for body in pages {
                let (mut connection, _) = listener.accept().expect("accept signed S3 request");
                let mut request = Vec::new();
                let mut chunk = [0_u8; 1024];
                while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                    let count = connection.read(&mut chunk).expect("read HTTP request");
                    assert_ne!(count, 0, "request ended before HTTP headers");
                    request.extend_from_slice(&chunk[..count]);
                    assert!(request.len() < 16 * 1024, "request headers exceeded limit");
                }
                let request = String::from_utf8(request).expect("HTTP request is UTF-8");
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                connection
                    .write_all(response.as_bytes())
                    .expect("send S3 version list");
                requests.push(request);
            }
            requests
        });
        let backend = S3StorageBackend {
            store: Arc::new(InMemory::new()),
            signer: Arc::new(
                AmazonS3Builder::new()
                    .with_region("us-east-1")
                    .with_bucket_name("test-bucket")
                    .with_access_key_id("test-access-key")
                    .with_secret_access_key("test-secret-key")
                    .with_endpoint(format!("http://127.0.0.1:{endpoint_port}"))
                    .with_allow_http(true)
                    .build()
                    .expect("configure test S3 signer"),
            ),
            management_client: build_s3_management_client(
                "127.0.0.1",
                &[format!("127.0.0.1:{endpoint_port}").parse().unwrap()],
                None,
            )
            .expect("configure test S3 management client"),
            endpoint_host: "127.0.0.1".into(),
            endpoint_port,
            allow_http: true,
            runtime: shared_runtime().expect("storage runtime"),
            prefix: "zelyra".into(),
        };

        let first = backend.list_file_versions(29, file_ref, None, 1).unwrap();
        assert_eq!(first.versions.len(), 1);
        assert_eq!(first.versions[0].version_id, "content-v2");
        let second = backend
            .list_file_versions(29, file_ref, first.next_cursor.as_deref(), 1)
            .unwrap();
        assert_eq!(second.versions.len(), 1);
        assert_eq!(second.versions[0].object, S3FileObjectKind::Manifest);
        assert_eq!(second.versions[0].version_id, "manifest-v1");
        assert!(second.next_cursor.is_none());

        let requests = server.join().expect("S3 version server completed");
        for request in &requests {
            let request_line = request.lines().next().expect("HTTP request line");
            assert!(request_line.starts_with("GET /test-bucket/?"));
            assert!(request_line.contains("X-Amz-Algorithm=AWS4-HMAC-SHA256"));
        }
        let query = |request: &str| {
            let target = request
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .expect("request target");
            Url::parse(&format!("http://127.0.0.1:{endpoint_port}{target}"))
                .expect("signed target URL")
                .query_pairs()
                .map(|(key, value)| (key.into_owned(), value.into_owned()))
                .collect::<Vec<_>>()
        };
        for (request, expected_marker) in requests.iter().zip([None, Some("content-v1")]) {
            let query = query(request);
            assert!(query
                .iter()
                .any(|(key, value)| key == "versions" && value.is_empty()));
            assert!(query
                .iter()
                .any(|(key, value)| key == "prefix" && value == &content_key));
            assert!(query
                .iter()
                .any(|(key, value)| key == "max-keys" && value == "1"));
            assert_eq!(
                query
                    .iter()
                    .find(|(key, _)| key == "version-id-marker")
                    .map(|(_, value)| value.as_str()),
                expected_marker
            );
        }
        assert!(backend.list_file_versions(30, file_ref, None, 1).is_err());
        assert!(backend.list_file_versions(29, "../other", None, 1).is_err());
    }

    #[test]
    fn https_backend_setup_installs_the_shared_rustls_provider() {
        let backend = S3StorageBackend::new(
            S3StorageConfig::new(
                "https://127.0.0.1:19090",
                "us-east-1",
                "business-files",
                "test-access-key",
                "test-secret-key",
            )
            .with_private_endpoint_access(true),
        )
        .expect("configure HTTPS S3 client without starting a network request");
        assert!(backend.capabilities().streaming_writes);
        assert!(rustls::crypto::CryptoProvider::get_default().is_some());
    }

    #[test]
    fn endpoint_address_policy_rejects_link_local_and_accepts_explicit_private_ranges() {
        assert!(is_public_or_allowed_private("10.12.0.5".parse().unwrap()));
        assert!(is_public_or_allowed_private(
            "fd12:3456::5".parse().unwrap()
        ));
        assert!(!is_public_or_allowed_private(
            "169.254.169.254".parse().unwrap()
        ));
        assert!(!is_public_or_allowed_private("fe80::1".parse().unwrap()));
        assert!(!is_public_or_allowed_private("0.0.0.0".parse().unwrap()));
    }

    #[test]
    fn storage_prefix_and_bucket_names_are_path_safe() {
        assert!(valid_bucket_name("company-files-01"));
        assert!(!valid_bucket_name("../bucket"));
        assert!(validate_prefix("business/private-files").is_ok());
        assert!(validate_prefix("business/../private-files").is_err());
    }

    #[test]
    fn object_storage_file_ref_contract_stages_verifies_and_deletes() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local S3 test endpoint");
        let endpoint_port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut connection, _) = listener.accept().expect("accept Object Lock status");
            let mut request = Vec::new();
            let mut chunk = [0_u8; 1024];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                let count = connection.read(&mut chunk).expect("read HTTP request");
                assert_ne!(count, 0, "request ended before HTTP headers");
                request.extend_from_slice(&chunk[..count]);
                assert!(request.len() < 16 * 1024, "request headers exceeded limit");
            }
            let request = String::from_utf8(request).expect("HTTP request is UTF-8");
            assert!(request.lines().next().unwrap().contains("object-lock="));
            let body = b"<Error><Code>ObjectLockConfigurationNotFoundError</Code></Error>";
            let response = format!(
                "HTTP/1.1 404 Not Found\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            connection
                .write_all(response.as_bytes())
                .and_then(|()| connection.write_all(body))
                .expect("send Object Lock status");
        });
        let backend = S3StorageBackend {
            store: Arc::new(InMemory::new()),
            signer: Arc::new(
                AmazonS3Builder::new()
                    .with_region("us-east-1")
                    .with_bucket_name("test-bucket")
                    .with_access_key_id("test-access-key")
                    .with_secret_access_key("test-secret-key")
                    .with_endpoint(format!("http://127.0.0.1:{endpoint_port}"))
                    .with_allow_http(true)
                    .build()
                    .expect("configure test S3 signer"),
            ),
            management_client: build_s3_management_client(
                "127.0.0.1",
                &[format!("127.0.0.1:{endpoint_port}").parse().unwrap()],
                None,
            )
            .expect("configure test S3 management client"),
            endpoint_host: "127.0.0.1".into(),
            endpoint_port,
            allow_http: true,
            runtime: shared_runtime().expect("storage runtime"),
            prefix: "zelyra".into(),
        };
        assert!(backend.capabilities().streaming_reads);
        let bytes = b"%PDF-1.7\nobject storage contract";
        let mut reader = Cursor::new(bytes);
        let staged = backend
            .stage_upload(17, &mut reader, 1024, &["application/pdf".into()])
            .expect("stage object through multipart contract");
        let expected = staged.metadata().clone();
        let published = staged.publish().expect("publish object and manifest");
        assert_eq!(published, expected);
        assert!(backend.capabilities().metadata);
        assert!(backend.capabilities().listing);
        assert_eq!(
            backend
                .metadata_upload(17, &expected.file_ref, 1024)
                .expect("read metadata without downloading object bytes"),
            expected
        );
        let mut expected_files = vec![expected.clone()];
        for bytes in [
            b"%PDF-1.7\nsecond object".as_slice(),
            b"%PDF-1.7\nthird object".as_slice(),
        ] {
            let mut reader = Cursor::new(bytes);
            let staged = backend
                .stage_upload(17, &mut reader, 1024, &["application/pdf".into()])
                .expect("stage another object in the same tenant namespace");
            expected_files.push(staged.publish().expect("publish second FileRef"));
        }
        expected_files.sort_by(|left, right| left.file_ref.cmp(&right.file_ref));
        let first_page = backend
            .list_uploads(17, None, 2, 1024)
            .expect("list metadata in the fixed tenant prefix");
        assert_eq!(first_page.files, expected_files[..2]);
        assert_eq!(
            first_page.next_cursor.as_deref(),
            Some(expected_files[1].file_ref.as_str())
        );
        let second_page = backend
            .list_uploads(17, first_page.next_cursor.as_deref(), 2, 1024)
            .expect("continue listing after the last returned FileRef");
        assert_eq!(second_page.files, expected_files[2..]);
        assert_eq!(second_page.next_cursor, None);
        assert!(backend
            .list_uploads(18, None, 2, 1024)
            .expect("other tenant has an independent namespace")
            .files
            .is_empty());

        let spool_prefix = format!(".zelyra-s3-verified-{}-", std::process::id());
        let spool_files = || -> HashSet<PathBuf> {
            std::fs::read_dir(std::env::temp_dir())
                .expect("read temporary directory")
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with(&spool_prefix))
                })
                .collect()
        };
        let spool_files_before = spool_files();
        let mut verified = backend
            .open_verified_upload(17, &expected.file_ref, 1024)
            .expect("verify object before returning the stream");
        assert_eq!(verified.metadata(), &expected);
        let spool_files_during_read = spool_files();
        let created_spools = spool_files_during_read
            .difference(&spool_files_before)
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(created_spools.len(), 1);
        let mut actual = Vec::new();
        verified.read_to_end(&mut actual).unwrap();
        assert_eq!(actual, bytes);
        drop(verified);
        assert!(!created_spools[0].exists());

        let object_path = backend
            .object_path(17, &expected.file_ref, false, false)
            .unwrap();
        backend
            .runtime
            .block_on(backend.store.put(
                &object_path,
                b"%PDF-1.7\ntamper storage contract".to_vec().into(),
            ))
            .expect("replace the object with tampered content");
        assert_eq!(
            backend
                .metadata_upload(17, &expected.file_ref, 1024)
                .expect("metadata lookup does not read object bodies"),
            expected
        );
        let spool_files_before_rejected_read = spool_files();
        assert!(backend
            .open_verified_upload(17, &expected.file_ref, 1024)
            .is_err());
        assert_eq!(spool_files(), spool_files_before_rejected_read);

        assert!(backend
            .open_verified_upload(18, &expected.file_ref, 1024)
            .is_err());
        backend
            .remove_upload(17, &expected.file_ref)
            .expect("remove object and manifest");
        server.join().expect("Object Lock status server completed");
        assert!(backend
            .open_verified_upload(17, &expected.file_ref, 1024)
            .is_err());
    }

    #[test]
    #[ignore = "requires a local S3-compatible service and pre-created test bucket"]
    fn s3_backend_roundtrips_with_local_provider() {
        let endpoint = std::env::var("ZELYRA_S3_TEST_ENDPOINT")
            .expect("local S3 test endpoint must be configured");
        let bucket = std::env::var("ZELYRA_S3_TEST_BUCKET")
            .expect("local S3 test bucket must be configured");
        let access_key = std::env::var("ZELYRA_S3_TEST_ACCESS_KEY")
            .expect("local S3 test access key must be configured");
        let secret_key = std::env::var("ZELYRA_S3_TEST_SECRET_KEY")
            .expect("local S3 test secret key must be configured");
        let test_prefix = format!(
            "zelyra-ci-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system clock is after the Unix epoch")
                .as_nanos()
        );
        let backend = S3StorageBackend::new(
            S3StorageConfig::new(endpoint, "us-east-1", bucket, access_key, secret_key)
                .with_private_endpoint_access(true)
                .with_local_http(true)
                .with_prefix(test_prefix),
        )
        .expect("configure local S3 backend");
        let bytes = b"%PDF-1.7\nlocal S3 integration";
        let mut reader = Cursor::new(bytes);
        let staged = backend
            .stage_upload(29, &mut reader, 1024, &["application/pdf".into()])
            .expect("stage PDF in local S3 service");
        let expected = staged.metadata().clone();
        let mut expected_files = vec![expected.clone()];
        for bytes in [
            b"%PDF-1.7\nsecond S3 object".as_slice(),
            b"%PDF-1.7\nthird S3 object".as_slice(),
        ] {
            let mut reader = Cursor::new(bytes);
            let staged = backend
                .stage_upload(29, &mut reader, 1024, &["application/pdf".into()])
                .expect("stage another FileRef in the tenant namespace");
            expected_files.push(staged.metadata().clone());
            staged.publish().expect("publish another S3 FileRef");
        }
        expected_files.sort_by(|left, right| left.file_ref.cmp(&right.file_ref));
        let mut foreign_reader = Cursor::new(b"%PDF-1.7\nforeign tenant object");
        let foreign = backend
            .stage_upload(30, &mut foreign_reader, 1024, &["application/pdf".into()])
            .expect("stage a FileRef in another tenant namespace")
            .publish()
            .expect("publish foreign tenant FileRef");
        assert!(matches!(
            backend.bucket_versioning_status(),
            Ok(S3BucketVersioningStatus::Unversioned
                | S3BucketVersioningStatus::Enabled
                | S3BucketVersioningStatus::Suspended)
        ));
        let published = staged.publish().expect("publish S3 FileRef");
        assert_eq!(published, expected);
        let capabilities = FileStorageBackend::capabilities(&backend);
        assert!(capabilities.metadata);
        assert!(capabilities.listing);
        assert!(capabilities.versioning);
        assert_eq!(
            backend
                .metadata_upload(29, &expected.file_ref, 1024)
                .expect("read S3 FileRef metadata"),
            expected
        );
        let version_history = backend
            .list_file_versions(29, &expected.file_ref, None, 10)
            .expect("list versions of both objects in an S3 FileRef");
        assert_eq!(version_history.versions.len(), 2);
        assert!(version_history
            .versions
            .iter()
            .any(|version| version.object == S3FileObjectKind::Content && version.is_latest));
        assert!(version_history
            .versions
            .iter()
            .any(|version| version.object == S3FileObjectKind::Manifest && version.is_latest));
        assert!(version_history.next_cursor.is_none());
        let foreign_versions = backend
            .list_file_versions(30, &expected.file_ref, None, 10)
            .expect("a different tenant has a separate FileRef namespace");
        assert!(foreign_versions.versions.is_empty());
        let first_page = backend
            .list_uploads(29, None, 2, 1024)
            .expect("list the first tenant S3 FileRef page");
        assert_eq!(first_page.files, expected_files[..2]);
        assert_eq!(
            first_page.next_cursor.as_deref(),
            Some(expected_files[1].file_ref.as_str())
        );
        let second_page = backend
            .list_uploads(29, first_page.next_cursor.as_deref(), 2, 1024)
            .expect("list the remaining tenant S3 FileRef page");
        assert_eq!(second_page.files, expected_files[2..]);
        assert_eq!(second_page.next_cursor, None);
        let foreign_page = backend
            .list_uploads(30, None, 10, 1024)
            .expect("list the separate tenant S3 namespace");
        assert_eq!(
            foreign_page.files.as_slice(),
            std::slice::from_ref(&foreign)
        );
        let mut verified = backend
            .open_verified_upload(29, &expected.file_ref, 1024)
            .expect("verify FileRef from local S3 service");
        let mut actual = Vec::new();
        verified.read_to_end(&mut actual).unwrap();
        assert_eq!(actual, bytes);
        match backend.remove_upload(29, &expected.file_ref) {
            Ok(()) => assert!(backend
                .metadata_upload(29, &expected.file_ref, 1024)
                .is_err()),
            Err(error)
                if error
                    .0
                    .contains("Object Lock configuration cannot be confirmed") =>
            {
                // Providers that do not implement GetObjectLockConfiguration
                // must fail closed. Confirm the FileRef remains readable; the
                // isolated test bucket is then cleaned up below without using
                // the application deletion path.
                let mut retained = backend
                    .open_verified_upload(29, &expected.file_ref, 1024)
                    .expect("refused deletion leaves the FileRef available");
                let mut retained_bytes = Vec::new();
                retained.read_to_end(&mut retained_bytes).unwrap();
                assert_eq!(retained_bytes, bytes);
                let object_path = backend
                    .object_path(29, &expected.file_ref, false, false)
                    .unwrap();
                let manifest_path = backend
                    .object_path(29, &expected.file_ref, false, true)
                    .unwrap();
                backend
                    .runtime
                    .block_on(backend.store.delete(&object_path))
                    .expect("clean the isolated test object");
                backend
                    .runtime
                    .block_on(backend.store.delete(&manifest_path))
                    .expect("clean the isolated test manifest");
            }
            Err(error) => panic!("unexpected S3 deletion result: {error}"),
        }
        for file in expected_files {
            for path in [
                backend
                    .object_path(29, &file.file_ref, false, false)
                    .unwrap(),
                backend
                    .object_path(29, &file.file_ref, false, true)
                    .unwrap(),
            ] {
                backend
                    .runtime
                    .block_on(backend.store.delete(&path))
                    .expect("clean the isolated test tenant objects");
            }
        }
        for path in [
            backend
                .object_path(30, &foreign.file_ref, false, false)
                .unwrap(),
            backend
                .object_path(30, &foreign.file_ref, false, true)
                .unwrap(),
        ] {
            backend
                .runtime
                .block_on(backend.store.delete(&path))
                .expect("clean the isolated foreign-tenant test objects");
        }
    }
}
