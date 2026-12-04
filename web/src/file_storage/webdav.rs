use super::{
    create_private_file, detect_media_type, is_canonical_uuid, random_uuid, FileStorage,
    FileStorageBackend, FileStorageCapabilities, FileStorageError, StagedFileUpload, StoredFile,
    VerifiedFileStream, MAX_UPLOAD_BYTES,
};
use bytes::Bytes;
use futures_util::TryStreamExt;
use quick_xml::{events::Event, Reader as XmlReader};
use sha2::{Digest, Sha256};
use std::{
    fmt,
    fs::{self, File},
    io::{self, Read, Seek},
    net::{IpAddr, ToSocketAddrs},
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    runtime::Runtime,
};
use url::Url;
use zeroize::Zeroize;

const WEBDAV_MANIFEST_MAX_BYTES: u64 = 512;
const WEBDAV_LIST_PAGE_MAX: usize = 128;
const WEBDAV_LIST_SCAN_MAX: usize = 10_000;
const WEBDAV_PROPFIND_MAX_BYTES: usize = 1024 * 1024;
const WEBDAV_REMOTE_TIMEOUT: Duration = Duration::from_secs(30);
const WEBDAV_UPLOAD_CHUNK_BYTES: usize = 64 * 1024;

/// Server-owned WebDAV credentials and an absolute remote storage root.
pub struct WebDavStorageConfig {
    endpoint: String,
    username: String,
    password: String,
    root: String,
    allow_local_http: bool,
}

impl WebDavStorageConfig {
    pub fn new(
        endpoint: impl Into<String>,
        username: impl Into<String>,
        password: impl Into<String>,
        root: impl Into<String>,
    ) -> Self {
        Self {
            endpoint: endpoint.into(),
            username: username.into(),
            password: password.into(),
            root: root.into(),
            allow_local_http: false,
        }
    }

    /// Allows loopback HTTP for local development and acceptance services.
    pub fn with_local_http(mut self, enabled: bool) -> Self {
        self.allow_local_http = enabled;
        self
    }
}

impl Drop for WebDavStorageConfig {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}

impl fmt::Debug for WebDavStorageConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WebDavStorageConfig")
            .field("endpoint", &"[configured]")
            .field("username", &"[redacted]")
            .field("password", &"[redacted]")
            .field("root", &self.root)
            .finish()
    }
}

struct WebDavConnectionConfig {
    base_url: Url,
    username: String,
    password: String,
    root: String,
}

impl Drop for WebDavConnectionConfig {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}

/// Tenant-scoped WebDAV backend. The endpoint is operator-owned, redirects are
/// disabled, and DNS answers are pinned at construction.
pub struct WebDavStorageBackend {
    config: Arc<WebDavConnectionConfig>,
    client: reqwest::Client,
    runtime: Arc<Runtime>,
}

impl WebDavStorageBackend {
    pub fn new(mut config: WebDavStorageConfig) -> Result<Self, FileStorageError> {
        if config.username.trim().is_empty()
            || config.username.len() > 128
            || config.username.chars().any(char::is_control)
            || config.password.is_empty()
            || config.password.len() > 1024
        {
            return Err(FileStorageError(
                "WebDAV storage credentials are incomplete or invalid".into(),
            ));
        }
        let root = normalize_webdav_root(&config.root)?;
        let mut base_url = Url::parse(&config.endpoint)
            .map_err(|_| FileStorageError("WebDAV endpoint URL is invalid".into()))?;
        if !base_url.username().is_empty()
            || base_url.password().is_some()
            || base_url.query().is_some()
            || base_url.fragment().is_some()
            || !matches!(base_url.scheme(), "https" | "http")
        {
            return Err(FileStorageError(
                "WebDAV endpoint must use HTTPS and must not contain credentials, query, or fragment"
                    .into(),
            ));
        }
        let allow_local_http = base_url.scheme() == "http" && config.allow_local_http;
        if base_url.scheme() == "http" && !config.allow_local_http {
            return Err(FileStorageError(
                "WebDAV endpoint must use HTTPS (local HTTP requires explicit loopback mode)"
                    .into(),
            ));
        }
        let endpoint_host = base_url
            .host_str()
            .ok_or_else(|| FileStorageError("WebDAV endpoint must include a host".into()))?
            .to_owned();
        let port = base_url
            .port_or_known_default()
            .ok_or_else(|| FileStorageError("WebDAV endpoint port is invalid".into()))?;
        let mut addresses = (endpoint_host.as_str(), port)
            .to_socket_addrs()
            .map_err(|_| FileStorageError("WebDAV endpoint DNS lookup failed".into()))?
            .collect::<Vec<_>>();
        addresses.sort_unstable();
        addresses.dedup();
        if addresses.is_empty()
            || addresses.iter().any(|address| {
                if allow_local_http {
                    !address.ip().is_loopback()
                } else {
                    !valid_webdav_endpoint_ip(address.ip())
                }
            })
        {
            return Err(FileStorageError(
                "WebDAV endpoint resolves to an address outside its network policy".into(),
            ));
        }
        if !base_url.path().ends_with('/') {
            let path = format!("{}/", base_url.path());
            base_url.set_path(&path);
        }
        let runtime = shared_runtime()?;
        let mut builder = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(WEBDAV_REMOTE_TIMEOUT);
        if endpoint_host.parse::<IpAddr>().is_err() {
            builder = builder.resolve_to_addrs(&endpoint_host, &addresses);
        }
        let client = runtime
            .block_on(async { builder.build() })
            .map_err(|_| FileStorageError("WebDAV HTTP client could not be built".into()))?;
        let connection = Arc::new(WebDavConnectionConfig {
            base_url,
            username: std::mem::take(&mut config.username),
            password: std::mem::take(&mut config.password),
            root,
        });
        Ok(Self {
            config: connection,
            client,
            runtime,
        })
    }

    fn tenant_path(&self, tenant_id: i64) -> Result<String, FileStorageError> {
        if tenant_id < 0 {
            return Err(FileStorageError(
                "tenant id must be a non-negative integer".into(),
            ));
        }
        Ok(format!("{}/tenants/{tenant_id}", self.config.root))
    }

    fn remote_url(&self, path: &str) -> Result<Url, FileStorageError> {
        self.config
            .base_url
            .join(path.trim_start_matches('/'))
            .map_err(|_| FileStorageError("WebDAV object path is invalid".into()))
    }

    fn request(
        &self,
        method: reqwest::Method,
        path: &str,
    ) -> Result<reqwest::RequestBuilder, FileStorageError> {
        let url = self.remote_url(path)?;
        Ok(self
            .client
            .request(method, url)
            .basic_auth(&self.config.username, Some(&self.config.password)))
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
                "WebDAV FileRef or size limit is invalid".into(),
            ));
        }
        let tenant_path = self.tenant_path(tenant_id)?;
        let base = format!("{tenant_path}/{file_ref}");
        let manifest_path = format!("{base}.meta");
        let manifest_properties = self.propfind(&manifest_path, "0")?;
        if manifest_properties.len() != 1
            || manifest_properties[0].is_collection
            || manifest_properties[0].content_length > WEBDAV_MANIFEST_MAX_BYTES
        {
            return Err(FileStorageError(
                "stored WebDAV manifest is not a bounded regular file".into(),
            ));
        }
        let bytes = self.get_bounded(&manifest_path, WEBDAV_MANIFEST_MAX_BYTES)?;
        if bytes.len() as u64 != manifest_properties[0].content_length {
            return Err(FileStorageError(
                "stored WebDAV manifest length is invalid".into(),
            ));
        }
        let manifest = std::str::from_utf8(&bytes)
            .map_err(|_| FileStorageError("stored WebDAV manifest is invalid".into()))?;
        let mut fields = manifest.lines();
        let media_type = match fields.next().unwrap_or_default() {
            "application/pdf" => "application/pdf",
            "image/png" => "image/png",
            "image/jpeg" => "image/jpeg",
            _ => return Err(FileStorageError("stored WebDAV manifest is invalid".into())),
        };
        let size_bytes = fields
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|size| *size > 0 && *size <= max_size_bytes && *size <= MAX_UPLOAD_BYTES)
            .ok_or_else(|| FileStorageError("stored WebDAV manifest is invalid".into()))?;
        let sha256 = fields.next().unwrap_or_default();
        if fields.next().is_some() || !super::is_sha256_hex(sha256) {
            return Err(FileStorageError("stored WebDAV manifest is invalid".into()));
        }
        let object_properties = self.propfind(&base, "0")?;
        if object_properties.len() != 1
            || object_properties[0].is_collection
            || object_properties[0].content_length != size_bytes
        {
            return Err(FileStorageError(
                "stored WebDAV file size or type does not match its manifest".into(),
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

    fn propfind(&self, path: &str, depth: &str) -> Result<Vec<WebDavEntry>, FileStorageError> {
        let request = self
            .request(
                reqwest::Method::from_bytes(b"PROPFIND").expect("static method"),
                path,
            )?
            .header("Depth", depth)
            .header("Content-Type", "application/xml; charset=utf-8")
            .body("<d:propfind xmlns:d=\"DAV:\"><d:allprop/></d:propfind>");
        let response = self
            .runtime
            .block_on(async { request.send().await })
            .map_err(|_| FileStorageError("WebDAV property lookup failed".into()))?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(FileStorageError("webdav:not-found".into()));
        }
        if response.status() != reqwest::StatusCode::MULTI_STATUS {
            return Err(FileStorageError(
                "WebDAV property lookup returned an unexpected status".into(),
            ));
        }
        let bytes = self
            .runtime
            .block_on(read_response_bounded(response, WEBDAV_PROPFIND_MAX_BYTES))?;
        parse_webdav_multistatus(&bytes)
    }

    fn get_bounded(&self, path: &str, max_bytes: u64) -> Result<Vec<u8>, FileStorageError> {
        let request = self.request(reqwest::Method::GET, path)?;
        let response = self
            .runtime
            .block_on(async { request.send().await })
            .map_err(|_| FileStorageError("WebDAV object download failed".into()))?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(FileStorageError("WebDAV object download failed".into()));
        }
        self.runtime
            .block_on(read_response_bounded(response, max_bytes as usize))
    }

    fn ensure_collections(&self, path: &str) -> Result<(), FileStorageError> {
        let mut current = String::new();
        for segment in path.split('/').filter(|segment| !segment.is_empty()) {
            current.push('/');
            current.push_str(segment);
            match self.remote_collection_exists(&current)? {
                true => {}
                false => {
                    let request = self.request(
                        reqwest::Method::from_bytes(b"MKCOL").expect("static method"),
                        &current,
                    )?;
                    let response = self
                        .runtime
                        .block_on(async { request.send().await })
                        .map_err(|_| {
                            FileStorageError("WebDAV collection creation failed".into())
                        })?;
                    if response.status() != reqwest::StatusCode::CREATED
                        && response.status() != reqwest::StatusCode::METHOD_NOT_ALLOWED
                    {
                        return Err(FileStorageError("WebDAV collection creation failed".into()));
                    }
                    if !self.remote_collection_exists(&current)? {
                        return Err(FileStorageError(
                            "WebDAV collection could not be verified".into(),
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    fn remote_collection_exists(&self, path: &str) -> Result<bool, FileStorageError> {
        match self.propfind(path, "0") {
            Ok(entries) if entries.len() == 1 && entries[0].is_collection => Ok(true),
            Ok(_) => Err(FileStorageError(
                "WebDAV storage path is not a collection".into(),
            )),
            Err(error) if error.0 == "webdav:not-found" => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn put_file(
        &self,
        path: &str,
        local_path: &std::path::Path,
        size: u64,
    ) -> Result<(), FileStorageError> {
        let local_path = local_path.to_owned();
        self.runtime.block_on(async {
            let file = tokio::fs::File::open(local_path)
                .await
                .map_err(|_| FileStorageError("local WebDAV staging file is unavailable".into()))?;
            let stream = futures_util::stream::try_unfold(file, |mut file| async move {
                let mut buffer = vec![0_u8; WEBDAV_UPLOAD_CHUNK_BYTES];
                let read = file.read(&mut buffer).await?;
                if read == 0 {
                    return Ok::<Option<(Bytes, tokio::fs::File)>, io::Error>(None);
                }
                buffer.truncate(read);
                Ok::<Option<(Bytes, tokio::fs::File)>, io::Error>(Some((Bytes::from(buffer), file)))
            });
            let body = reqwest::Body::wrap_stream(stream);
            let request = self
                .request(reqwest::Method::PUT, path)?
                .header(reqwest::header::CONTENT_LENGTH, size)
                .body(body);
            let response = request
                .send()
                .await
                .map_err(|_| FileStorageError("WebDAV upload staging failed".into()))?;
            if response.status() != reqwest::StatusCode::CREATED
                && response.status() != reqwest::StatusCode::NO_CONTENT
            {
                return Err(FileStorageError("WebDAV upload staging failed".into()));
            }
            Ok(())
        })
    }

    fn move_file(&self, source: &str, destination: &str) -> Result<(), FileStorageError> {
        let destination_url = self.remote_url(destination)?;
        let request = self
            .request(
                reqwest::Method::from_bytes(b"MOVE").expect("static method"),
                source,
            )?
            .header("Destination", destination_url.as_str())
            .header("Overwrite", "F");
        let response = self
            .runtime
            .block_on(async { request.send().await })
            .map_err(|_| FileStorageError("WebDAV file publication failed".into()))?;
        if response.status() != reqwest::StatusCode::CREATED
            && response.status() != reqwest::StatusCode::NO_CONTENT
        {
            return Err(FileStorageError("WebDAV file publication failed".into()));
        }
        Ok(())
    }

    fn delete_path(&self, path: &str) -> Result<(), FileStorageError> {
        let request = self.request(reqwest::Method::DELETE, path)?;
        let response = self
            .runtime
            .block_on(async { request.send().await })
            .map_err(|_| FileStorageError("WebDAV object deletion failed".into()))?;
        if response.status() != reqwest::StatusCode::NO_CONTENT
            && response.status() != reqwest::StatusCode::OK
        {
            return Err(FileStorageError("WebDAV object deletion failed".into()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        normalize_webdav_root, parse_webdav_multistatus, WebDavStorageBackend, WebDavStorageConfig,
    };
    use crate::file_storage::FileStorageBackend;
    use std::io::Cursor;

    #[test]
    fn webdav_response_parser_accepts_only_bounded_namespaced_entries() {
        let xml = br#"<?xml version="1.0"?>
            <D:multistatus xmlns:D="DAV:">
              <D:response><D:href>/dav/zelyra/tenants/7/</D:href>
                <D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop></D:propstat>
              </D:response>
              <D:response><D:href>/dav/zelyra/tenants/7/a.pdf.meta</D:href>
                <D:propstat><D:prop><D:getcontentlength>42</D:getcontentlength></D:prop></D:propstat>
              </D:response>
            </D:multistatus>"#;
        let entries = parse_webdav_multistatus(xml).unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries[0].is_collection);
        assert_eq!(entries[1].content_length, 42);
        assert!(parse_webdav_multistatus(
            b"<!DOCTYPE x [<!ENTITY x \"bad\">]><D:multistatus xmlns:D=\"DAV:\"/>"
        )
        .is_err());
        assert!(normalize_webdav_root("/zelyra/private").is_ok());
        assert!(normalize_webdav_root("relative").is_err());
        assert!(normalize_webdav_root("/zelyra/../outside").is_err());
        let config = WebDavStorageConfig::new(
            "https://webdav.example.test/dav/",
            "operator",
            "secret-password",
            "/zelyra/private",
        );
        assert!(!format!("{config:?}").contains("secret-password"));
    }

    #[test]
    #[ignore = "requires a local authenticated WebDAV acceptance service"]
    fn webdav_backend_roundtrips_verified_tenant_files() {
        let endpoint = std::env::var("ZELYRA_TEST_WEBDAV_ENDPOINT").expect("WebDAV endpoint");
        let username = std::env::var("ZELYRA_TEST_WEBDAV_USERNAME").expect("WebDAV username");
        let password = std::env::var("ZELYRA_TEST_WEBDAV_PASSWORD").expect("WebDAV password");
        let root = std::env::var("ZELYRA_TEST_WEBDAV_ROOT").expect("WebDAV root");
        let backend = WebDavStorageBackend::new(
            WebDavStorageConfig::new(endpoint, username, password, root).with_local_http(true),
        )
        .unwrap();
        assert!(backend.capabilities().listing);
        let pdf = b"%PDF-1.7\nWebDAV acceptance payload\n";
        let mut reader = Cursor::new(pdf);
        let staged = backend
            .stage_upload(78, &mut reader, 1024, &["application/pdf".into()])
            .unwrap();
        let expected = staged.metadata().clone();
        assert_eq!(staged.publish().unwrap(), expected);
        let mut second_reader = Cursor::new(pdf);
        let second = backend
            .stage_upload(78, &mut second_reader, 1024, &["application/pdf".into()])
            .unwrap()
            .publish()
            .unwrap();
        let first_page = backend.list_uploads(78, None, 1, 1024).unwrap();
        assert_eq!(first_page.files.len(), 1);
        let second_page = backend
            .list_uploads(78, first_page.next_cursor.as_deref(), 1, 1024)
            .unwrap();
        assert_eq!(second_page.files.len(), 1);
        assert!(second_page.next_cursor.is_none());
        assert_eq!(
            backend
                .metadata_upload(78, &expected.file_ref, 1024)
                .unwrap(),
            expected
        );
        let mut stream = backend
            .open_verified_upload(78, &expected.file_ref, 1024)
            .unwrap();
        let mut downloaded = Vec::new();
        std::io::Read::read_to_end(&mut stream, &mut downloaded).unwrap();
        assert_eq!(downloaded, pdf);
        assert!(backend
            .open_verified_upload(79, &expected.file_ref, 1024)
            .is_err());
        backend.remove_upload(78, &expected.file_ref).unwrap();
        backend.remove_upload(78, &second.file_ref).unwrap();
        assert!(backend
            .metadata_upload(78, &expected.file_ref, 1024)
            .is_err());
    }
}

impl fmt::Debug for WebDavStorageBackend {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WebDavStorageBackend")
            .field("configured", &true)
            .field("endpoint", &"[configured]")
            .finish()
    }
}

#[derive(Debug)]
struct WebDavEntry {
    href: String,
    is_collection: bool,
    content_length: u64,
}

fn parse_webdav_multistatus(bytes: &[u8]) -> Result<Vec<WebDavEntry>, FileStorageError> {
    let mut reader = XmlReader::from_reader(io::Cursor::new(bytes));
    reader.config_mut().trim_text(true);
    let mut buffer = Vec::new();
    let mut stack = Vec::<String>::new();
    let mut entries = Vec::new();
    let mut current: Option<WebDavEntry> = None;
    let mut capture: Option<String> = None;
    let mut root_seen = false;
    let mut root_closed = false;
    loop {
        match reader.read_event_into(&mut buffer) {
            Ok(Event::Start(event)) => {
                let qualified_name = event.name();
                let name = xml_local_name(qualified_name.as_ref())?.to_owned();
                if stack.is_empty() {
                    if name != "multistatus" || root_seen {
                        return Err(FileStorageError("WebDAV response XML is invalid".into()));
                    }
                    root_seen = true;
                }
                if name == "response" {
                    if current.is_some() {
                        return Err(FileStorageError("WebDAV response XML is invalid".into()));
                    }
                    current = Some(WebDavEntry {
                        href: String::new(),
                        is_collection: false,
                        content_length: 0,
                    });
                } else if name == "collection" {
                    if let Some(entry) = current.as_mut() {
                        entry.is_collection = true;
                    }
                } else if name == "href" || name == "getcontentlength" {
                    capture = Some(name.to_owned());
                }
                stack.push(name);
            }
            Ok(Event::Empty(event)) => {
                let qualified_name = event.name();
                let name = xml_local_name(qualified_name.as_ref())?;
                if name == "collection" {
                    if let Some(entry) = current.as_mut() {
                        entry.is_collection = true;
                    }
                }
            }
            Ok(Event::Text(text)) => {
                if let (Some(field), Some(entry)) = (capture.as_deref(), current.as_mut()) {
                    let value = text
                        .decode()
                        .map_err(|_| FileStorageError("WebDAV response XML is invalid".into()))?;
                    match field {
                        "href" => entry.href.push_str(&value),
                        "getcontentlength" => {
                            entry.content_length = value.parse().map_err(|_| {
                                FileStorageError("WebDAV content length is invalid".into())
                            })?;
                        }
                        _ => {}
                    }
                }
            }
            Ok(Event::End(event)) => {
                let qualified_name = event.name();
                let name = xml_local_name(qualified_name.as_ref())?.to_owned();
                if stack.pop().as_deref() != Some(name.as_str()) {
                    return Err(FileStorageError("WebDAV response XML is invalid".into()));
                }
                if name == "href" || name == "getcontentlength" {
                    capture = None;
                }
                if name == "response" {
                    let entry = current
                        .take()
                        .ok_or_else(|| FileStorageError("WebDAV response XML is invalid".into()))?;
                    if entry.href.is_empty() {
                        return Err(FileStorageError("WebDAV response has no href".into()));
                    }
                    entries.push(entry);
                    if entries.len() > WEBDAV_LIST_SCAN_MAX + 1 {
                        return Err(FileStorageError(
                            "WebDAV directory exceeds the bounded listing scan".into(),
                        ));
                    }
                }
                if name == "multistatus" {
                    root_closed = true;
                }
            }
            Ok(Event::DocType(_)) | Ok(Event::CData(_)) => {
                return Err(FileStorageError("WebDAV response XML is invalid".into()))
            }
            Ok(Event::Eof) => break,
            Ok(Event::Decl(_) | Event::Comment(_) | Event::PI(_)) => {}
            Ok(Event::GeneralRef(_)) => {
                return Err(FileStorageError("WebDAV response XML is invalid".into()))
            }
            Err(_) => return Err(FileStorageError("WebDAV response XML is invalid".into())),
        }
        buffer.clear();
    }
    if !root_seen || !root_closed || !stack.is_empty() || current.is_some() {
        return Err(FileStorageError("WebDAV response XML is incomplete".into()));
    }
    Ok(entries)
}

fn xml_local_name(name: &[u8]) -> Result<&str, FileStorageError> {
    let local = name.rsplit(|byte| *byte == b':').next().unwrap_or(name);
    std::str::from_utf8(local)
        .map_err(|_| FileStorageError("WebDAV response XML is invalid".into()))
}

fn normalize_webdav_root(root: &str) -> Result<String, FileStorageError> {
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
            "WebDAV root must be an absolute path of safe segments".into(),
        ));
    }
    Ok(segments.join("/"))
}

fn valid_webdav_endpoint_ip(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            !address.is_unspecified()
                && !address.is_multicast()
                && !address.is_link_local()
                && !address.is_broadcast()
        }
        IpAddr::V6(address) => {
            if let Some(mapped) = address.to_ipv4_mapped() {
                valid_webdav_endpoint_ip(IpAddr::V4(mapped))
            } else {
                !address.is_unspecified()
                    && !address.is_multicast()
                    && !address.is_unicast_link_local()
            }
        }
    }
}

async fn read_response_bounded(
    response: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, FileStorageError> {
    let mut stream = response.bytes_stream();
    let mut output = Vec::new();
    while let Some(chunk) = stream
        .try_next()
        .await
        .map_err(|_| FileStorageError("WebDAV response could not be read".into()))?
    {
        if output.len().saturating_add(chunk.len()) > max_bytes {
            return Err(FileStorageError(
                "WebDAV response exceeds its bounded size".into(),
            ));
        }
        output.extend_from_slice(&chunk);
    }
    Ok(output)
}

fn shared_runtime() -> Result<Arc<Runtime>, FileStorageError> {
    static RUNTIME: OnceLock<Result<Arc<Runtime>, String>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .map(Arc::new)
                .map_err(|_| "WebDAV runtime could not be initialized".to_owned())
        })
        .clone()
        .map_err(FileStorageError)
}

fn create_private_staging_root() -> Result<PathBuf, FileStorageError> {
    let root = std::env::temp_dir().join(format!("zelyra-webdav-{}", random_uuid()?));
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&root).map_err(|_| {
        FileStorageError("private WebDAV staging directory could not be created".into())
    })?;
    Ok(root)
}

struct WebDavStagedUpload {
    backend: Arc<WebDavStorageBackend>,
    metadata: StoredFile,
    staging_object: String,
    staging_manifest: String,
    final_object: String,
    final_manifest: String,
    local_staged: Option<super::StagedUpload>,
    local_root: Option<PathBuf>,
    remote_staging_present: bool,
}

struct LocalWebDavStaging {
    staged: Option<super::StagedUpload>,
    root: Option<PathBuf>,
}

impl LocalWebDavStaging {
    fn staged(&self) -> &super::StagedUpload {
        self.staged
            .as_ref()
            .expect("local WebDAV staging is active")
    }

    fn into_parts(mut self) -> (super::StagedUpload, PathBuf) {
        (
            self.staged.take().expect("local WebDAV staging is active"),
            self.root.take().expect("local WebDAV staging root exists"),
        )
    }
}

impl Drop for LocalWebDavStaging {
    fn drop(&mut self) {
        self.staged.take();
        if let Some(root) = self.root.take() {
            let _ = fs::remove_dir_all(root);
        }
    }
}

impl fmt::Debug for WebDavStagedUpload {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WebDavStagedUpload")
            .field("tenant_id", &self.metadata.tenant_id)
            .field("size_bytes", &self.metadata.size_bytes)
            .finish()
    }
}

impl StagedFileUpload for WebDavStagedUpload {
    fn metadata(&self) -> &StoredFile {
        &self.metadata
    }

    fn publish(mut self: Box<Self>) -> Result<StoredFile, FileStorageError> {
        self.backend
            .move_file(&self.staging_object, &self.final_object)?;
        if self
            .backend
            .move_file(&self.staging_manifest, &self.final_manifest)
            .is_err()
        {
            let _ = self.backend.delete_path(&self.final_object);
            return Err(FileStorageError(
                "WebDAV manifest publication failed".into(),
            ));
        }
        self.remote_staging_present = false;
        let metadata = self.metadata.clone();
        self.remove_local_staging();
        Ok(metadata)
    }
}

impl WebDavStagedUpload {
    fn remove_local_staging(&mut self) {
        self.local_staged.take();
        if let Some(root) = self.local_root.take() {
            let _ = fs::remove_dir_all(root);
        }
    }
}

impl Drop for WebDavStagedUpload {
    fn drop(&mut self) {
        self.remove_local_staging();
        if !self.remote_staging_present {
            return;
        }
        let backend = Arc::clone(&self.backend);
        let object = self.staging_object.clone();
        let manifest = self.staging_manifest.clone();
        self.backend.runtime.spawn(async move {
            for path in [object, manifest] {
                if let Ok(request) = backend.request(reqwest::Method::DELETE, &path) {
                    let _ = request.send().await;
                }
            }
        });
    }
}

struct VerifiedWebDavFile {
    metadata: StoredFile,
    file: Option<File>,
    temp_path: Option<PathBuf>,
}

impl fmt::Debug for VerifiedWebDavFile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("VerifiedWebDavFile")
            .field("tenant_id", &self.metadata.tenant_id)
            .field("size_bytes", &self.metadata.size_bytes)
            .finish()
    }
}

impl Read for VerifiedWebDavFile {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.file
            .as_mut()
            .ok_or_else(|| io::Error::other("verified WebDAV stream is closed"))?
            .read(output)
    }
}

impl VerifiedFileStream for VerifiedWebDavFile {
    fn metadata(&self) -> &StoredFile {
        &self.metadata
    }
}

impl Drop for VerifiedWebDavFile {
    fn drop(&mut self) {
        self.file.take();
        if let Some(path) = self.temp_path.take() {
            let _ = fs::remove_file(path);
        }
    }
}

impl FileStorageBackend for WebDavStorageBackend {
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
    ) -> Result<super::FileStoragePage, FileStorageError> {
        if !(1..=WEBDAV_LIST_PAGE_MAX).contains(&limit)
            || max_size_bytes == 0
            || max_size_bytes > MAX_UPLOAD_BYTES
        {
            return Err(FileStorageError(
                "WebDAV file listing limits are invalid".into(),
            ));
        }
        if after_file_ref.is_some_and(|cursor| !is_canonical_uuid(cursor)) {
            return Err(FileStorageError(
                "WebDAV file listing cursor is invalid".into(),
            ));
        }
        let tenant_path = self.tenant_path(tenant_id)?;
        let entries = match self.propfind(&tenant_path, "1") {
            Ok(entries) => entries,
            Err(error) if error.0 == "webdav:not-found" => {
                return Ok(super::FileStoragePage::default())
            }
            Err(error) => return Err(error),
        };
        let tenant_url = self.remote_url(&tenant_path)?;
        let mut file_refs = Vec::new();
        for entry in entries {
            let href = tenant_url
                .join(&entry.href)
                .map_err(|_| FileStorageError("WebDAV listing href is invalid".into()))?;
            if href.scheme() != tenant_url.scheme()
                || href.host_str() != tenant_url.host_str()
                || href.port_or_known_default() != tenant_url.port_or_known_default()
            {
                return Err(FileStorageError(
                    "WebDAV listing contains a foreign endpoint".into(),
                ));
            }
            let tenant_path_url = tenant_url.path().trim_end_matches('/');
            let href_path = href.path().trim_end_matches('/');
            if href_path == tenant_path_url {
                continue;
            }
            let Some(name) = href_path.strip_prefix(&format!("{tenant_path_url}/")) else {
                return Err(FileStorageError(
                    "WebDAV listing escaped its tenant namespace".into(),
                ));
            };
            if name.contains('/') {
                return Err(FileStorageError(
                    "WebDAV listing contains a nested tenant path".into(),
                ));
            }
            if name == ".staging" {
                if !entry.is_collection {
                    return Err(FileStorageError("WebDAV staging path is invalid".into()));
                }
                continue;
            }
            if entry.is_collection {
                return Err(FileStorageError(
                    "WebDAV tenant namespace contains an unsupported collection".into(),
                ));
            }
            if let Some(file_ref) = name.strip_suffix(".meta") {
                if !is_canonical_uuid(file_ref) {
                    return Err(FileStorageError(
                        "WebDAV tenant namespace contains an invalid metadata name".into(),
                    ));
                }
                if after_file_ref.is_none_or(|cursor| file_ref > cursor) {
                    file_refs.push(file_ref.to_owned());
                }
            }
        }
        file_refs.sort_unstable();
        file_refs.dedup();
        if file_refs.len() > WEBDAV_LIST_SCAN_MAX {
            return Err(FileStorageError(
                "WebDAV tenant namespace exceeds the bounded listing scan".into(),
            ));
        }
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
        let local_stage = LocalWebDavStaging {
            staged: Some(local_staged),
            root: Some(local_root),
        };
        let metadata = local_stage.staged().metadata().clone();
        let tenant_path = self.tenant_path(tenant_id)?;
        let staging_dir = format!("{tenant_path}/.staging");
        let final_object = format!("{tenant_path}/{}", metadata.file_ref);
        let final_manifest = format!("{final_object}.meta");
        let staging_object = format!("{staging_dir}/{}.blob", metadata.file_ref);
        let staging_manifest = format!("{staging_dir}/{}.meta", metadata.file_ref);
        self.ensure_collections(&staging_dir)?;
        let content_path = local_stage
            .staged()
            .staging_path
            .as_ref()
            .cloned()
            .ok_or_else(|| FileStorageError("local WebDAV staging file is unavailable".into()))?;
        if let Err(error) = self.put_file(&staging_object, &content_path, metadata.size_bytes) {
            let _ = self.delete_path(&staging_object);
            return Err(error);
        }
        let manifest_path = local_stage
            .staged()
            .metadata_staging_path
            .as_ref()
            .cloned()
            .ok_or_else(|| FileStorageError("local WebDAV manifest is unavailable".into()))?;
        let manifest = match fs::read(manifest_path) {
            Ok(manifest) => manifest,
            Err(_) => {
                let _ = self.delete_path(&staging_object);
                return Err(FileStorageError(
                    "local WebDAV manifest is unavailable".into(),
                ));
            }
        };
        if manifest.len() as u64 > WEBDAV_MANIFEST_MAX_BYTES {
            let _ = self.delete_path(&staging_object);
            return Err(FileStorageError("local WebDAV manifest is invalid".into()));
        }
        let manifest_request = match self.request(reqwest::Method::PUT, &staging_manifest) {
            Ok(request) => request,
            Err(error) => {
                let _ = self.delete_path(&staging_object);
                return Err(error);
            }
        };
        let response = match self.runtime.block_on(async {
            manifest_request
                .header(reqwest::header::CONTENT_LENGTH, manifest.len())
                .body(manifest)
                .send()
                .await
        }) {
            Ok(response) => response,
            Err(_) => {
                let _ = self.delete_path(&staging_object);
                let _ = self.delete_path(&staging_manifest);
                return Err(FileStorageError("WebDAV manifest staging failed".into()));
            }
        };
        if response.status() != reqwest::StatusCode::CREATED
            && response.status() != reqwest::StatusCode::NO_CONTENT
        {
            let _ = self.delete_path(&staging_object);
            let _ = self.delete_path(&staging_manifest);
            return Err(FileStorageError("WebDAV manifest staging failed".into()));
        }
        let (local_staged, local_root) = local_stage.into_parts();
        Ok(Box::new(WebDavStagedUpload {
            backend: Arc::new(self.clone_for_staged()),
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
        let remote_path = format!("{}/{}", self.tenant_path(tenant_id)?, file_ref);
        let temp_path = std::env::temp_dir().join(format!("zelyra-webdav-read-{}", random_uuid()?));
        let file = create_private_file(&temp_path).map_err(|_| {
            FileStorageError("verified WebDAV download could not be staged locally".into())
        })?;
        let mut file = tokio::fs::File::from_std(file);
        let copy_result = self.runtime.block_on(async {
            let response = self
                .request(reqwest::Method::GET, &remote_path)?
                .send()
                .await
                .map_err(|_| FileStorageError("verified WebDAV download is unavailable".into()))?;
            if response.status() != reqwest::StatusCode::OK {
                return Err(FileStorageError(
                    "verified WebDAV download is unavailable".into(),
                ));
            }
            let mut stream = response.bytes_stream();
            let mut copied = 0_u64;
            while let Some(chunk) = stream
                .try_next()
                .await
                .map_err(|_| FileStorageError("verified WebDAV download is unavailable".into()))?
            {
                copied = copied.saturating_add(chunk.len() as u64);
                if copied > metadata.size_bytes {
                    return Err(FileStorageError(
                        "stored WebDAV file size is invalid".into(),
                    ));
                }
                file.write_all(&chunk).await.map_err(|_| {
                    FileStorageError("verified WebDAV download could not be staged".into())
                })?;
            }
            file.sync_all().await.map_err(|_| {
                FileStorageError("verified WebDAV download could not be staged".into())
            })?;
            Ok::<_, FileStorageError>((copied, file.into_std().await))
        });
        let (copied, file) = match copy_result {
            Ok(result) => result,
            Err(error) => {
                let _ = fs::remove_file(&temp_path);
                return Err(error);
            }
        };
        if copied != metadata.size_bytes {
            drop(file);
            let _ = fs::remove_file(&temp_path);
            return Err(FileStorageError(
                "stored WebDAV file size is invalid".into(),
            ));
        }
        drop(file);
        let mut file = match super::open_private_file(&temp_path) {
            Ok(file) => file,
            Err(_) => {
                let _ = fs::remove_file(&temp_path);
                return Err(FileStorageError(
                    "verified WebDAV download could not be opened".into(),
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
                        "verified WebDAV download could not be read".into(),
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
                "stored WebDAV content does not match its manifest".into(),
            ));
        }
        Ok(Box::new(VerifiedWebDavFile {
            metadata,
            file: Some(file),
            temp_path: Some(temp_path),
        }))
    }

    fn remove_upload(&self, tenant_id: i64, file_ref: &str) -> Result<(), FileStorageError> {
        self.read_file_metadata(tenant_id, file_ref, MAX_UPLOAD_BYTES)?;
        let tenant_path = self.tenant_path(tenant_id)?;
        self.delete_path(&format!("{tenant_path}/{file_ref}.meta"))?;
        self.delete_path(&format!("{tenant_path}/{file_ref}"))
    }
}

impl WebDavStorageBackend {
    fn clone_for_staged(&self) -> Self {
        let runtime = Arc::clone(&self.runtime);
        let config = Arc::clone(&self.config);
        let client = self.client.clone();
        Self {
            config,
            client,
            runtime,
        }
    }
}
