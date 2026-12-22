use crate::{ApiError, Error, PRODUCTION_URL, hex, sha512_hex};
use bytes::Bytes;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue, RETRY_AFTER};
use reqwest::multipart::{Form, Part};
use reqwest::{Method, Url, redirect};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sha2::{Digest, Sha512};
use std::fmt;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Longest the client waits before a retry. Rate limit windows are one minute.
const MAX_WAIT: Duration = Duration::from_secs(65);

/// A Modrinth personal access token. Its value is never shown by `Debug`.
#[derive(Clone)]
pub struct Token(String);

impl Token {
    /// Trims surrounding whitespace. Returns `None` for an empty token.
    pub fn new(value: &str) -> Option<Self> {
        let value = value.trim();
        (!value.is_empty()).then(|| Token(value.to_owned()))
    }

    /// The secret value. Do not log it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(<redacted>)")
    }
}

/// Progress notifications for logging. They never contain credentials.
#[derive(Debug, Clone)]
pub enum Event {
    Request {
        method: String,
        url: String,
    },
    Response {
        status: u16,
        ratelimit_remaining: Option<u64>,
    },
    Retry {
        reason: String,
        wait: Duration,
        attempt: u32,
    },
}

type Observer = Arc<dyn Fn(&Event) + Send + Sync>;

/// A write that dry-run mode recorded instead of sending.
#[derive(Debug, Clone, Serialize)]
pub struct PlannedRequest {
    pub method: String,
    pub path: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub query: Vec<(String, String)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Value>,
    pub required_scope: Option<&'static str>,
}

/// A file sent as part of a multipart request.
#[derive(Clone)]
pub struct FilePart {
    pub file_name: String,
    pub bytes: Vec<u8>,
}

/// Result of a completed download.
#[derive(Debug, Clone)]
pub struct Download {
    pub size: u64,
    pub sha512: String,
}

pub(crate) enum Body {
    Empty,
    Json(Value),
    Bytes {
        content_type: &'static str,
        bytes: Bytes,
    },
    /// `data` is always sent first, as Modrinth requires.
    Multipart {
        data: Value,
        files: Vec<(String, FilePart)>,
    },
}

impl Body {
    pub(crate) fn json(value: &impl Serialize) -> Result<Self, Error> {
        serde_json::to_value(value)
            .map(Body::Json)
            .map_err(|e| Error::InvalidInput(e.to_string()))
    }

    pub(crate) fn image(content_type: &'static str, bytes: Vec<u8>) -> Self {
        Body::Bytes {
            content_type,
            bytes: bytes.into(),
        }
    }
}

pub(crate) struct Request<'a> {
    pub method: Method,
    pub path: &'a [&'a str],
    pub query: Vec<(&'static str, String)>,
    pub body: Body,
    pub scope: Option<&'static str>,
    /// True if sending the request changes something on Modrinth.
    pub write: bool,
}

impl<'a> Request<'a> {
    pub fn get(path: &'a [&'a str]) -> Self {
        Request {
            method: Method::GET,
            path,
            query: Vec::new(),
            body: Body::Empty,
            scope: None,
            write: false,
        }
    }

    pub fn write(method: Method, path: &'a [&'a str], scope: &'static str) -> Self {
        Request {
            method,
            scope: Some(scope),
            write: true,
            ..Request::get(path)
        }
    }

    pub fn query(mut self, query: Vec<(&'static str, String)>) -> Self {
        self.query = query;
        self
    }

    pub fn body(mut self, body: Body) -> Self {
        self.body = body;
        self
    }
}

pub struct ClientBuilder {
    user_agent: String,
    base_url: String,
    token: Option<Token>,
    timeout: Duration,
    transfer_timeout: Duration,
    max_retries: u32,
    retry_delay: Duration,
    dry_run: bool,
    observer: Option<Observer>,
}

impl ClientBuilder {
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = url.into();
        self
    }
    pub fn token(mut self, token: Option<Token>) -> Self {
        self.token = token;
        self
    }
    /// Limit for ordinary requests. Default: 30 seconds.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
    /// Limit for uploads and downloads. Default: 10 minutes.
    pub fn transfer_timeout(mut self, timeout: Duration) -> Self {
        self.transfer_timeout = timeout;
        self
    }
    /// How often a request that is safe to repeat is retried. Default: 3.
    pub fn max_retries(mut self, retries: u32) -> Self {
        self.max_retries = retries;
        self
    }
    /// First backoff delay; it doubles on every attempt. Default: 500 ms.
    pub fn retry_delay(mut self, delay: Duration) -> Self {
        self.retry_delay = delay;
        self
    }
    /// Record writes instead of sending them. Reads are still sent.
    pub fn dry_run(mut self, dry_run: bool) -> Self {
        self.dry_run = dry_run;
        self
    }
    pub fn observer(mut self, observer: impl Fn(&Event) + Send + Sync + 'static) -> Self {
        self.observer = Some(Arc::new(observer));
        self
    }

    pub fn build(self) -> Result<Client, Error> {
        let base = Url::parse(self.base_url.trim_end_matches('/'))
            .map_err(|e| Error::InvalidInput(format!("invalid API URL: {e}")))?;
        require_secure(&base)?;
        if !base.username().is_empty() || base.password().is_some() {
            return Err(Error::InvalidInput(
                "the API URL must not contain credentials".into(),
            ));
        }
        let auth = self
            .token
            .as_ref()
            .map(|token| {
                let mut value = HeaderValue::from_str(token.expose()).map_err(|_| {
                    Error::InvalidInput("the token contains invalid characters".into())
                })?;
                value.set_sensitive(true);
                Ok(value)
            })
            .transpose()?;

        // Modrinth redirects renamed projects with 308, which keeps the method and body. Other
        // redirect codes would turn a write into a GET, so they are reported as errors instead.
        let api_policy = redirect::Policy::custom(|attempt| {
            let same_origin = attempt
                .previous()
                .last()
                .is_some_and(|previous| previous.origin() == attempt.url().origin());
            if attempt.previous().len() <= 5
                && same_origin
                && matches!(attempt.status().as_u16(), 307 | 308)
            {
                attempt.follow()
            } else {
                attempt.stop()
            }
        });
        let download_policy = redirect::Policy::custom(|attempt| {
            if attempt.previous().len() <= 5 && require_secure(attempt.url()).is_ok() {
                attempt.follow()
            } else {
                attempt.stop()
            }
        });
        let http = |policy| {
            reqwest::Client::builder()
                .user_agent(&self.user_agent)
                .connect_timeout(self.timeout.min(Duration::from_secs(15)))
                .redirect(policy)
                .build()
                .map_err(|e| Error::InvalidInput(format!("cannot create HTTP client: {e}")))
        };
        Ok(Client {
            api: http(api_policy)?,
            cdn: http(download_policy)?,
            base,
            auth,
            timeout: self.timeout,
            transfer_timeout: self.transfer_timeout,
            max_retries: self.max_retries,
            retry_delay: self.retry_delay,
            observer: self.observer,
            planned: self.dry_run.then(Arc::default),
        })
    }
}

fn require_secure(url: &Url) -> Result<(), Error> {
    let loopback = matches!(
        url.host_str(),
        Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
    );
    if url.scheme() == "https" || (url.scheme() == "http" && loopback) {
        Ok(())
    } else {
        Err(Error::InvalidInput(format!(
            "refusing insecure URL {url}: HTTPS is required"
        )))
    }
}

/// Modrinth API client. Cloning is cheap and shares connections.
#[derive(Clone)]
pub struct Client {
    api: reqwest::Client,
    /// Used for file downloads. It never sends the token.
    cdn: reqwest::Client,
    base: Url,
    auth: Option<HeaderValue>,
    timeout: Duration,
    transfer_timeout: Duration,
    max_retries: u32,
    retry_delay: Duration,
    observer: Option<Observer>,
    planned: Option<Arc<Mutex<Vec<PlannedRequest>>>>,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("base", &self.base.as_str())
            .field("authenticated", &self.auth.is_some())
            .finish_non_exhaustive()
    }
}

impl Client {
    /// `user_agent` must identify your application uniquely, as Modrinth requires.
    pub fn builder(user_agent: impl Into<String>) -> ClientBuilder {
        ClientBuilder {
            user_agent: user_agent.into(),
            base_url: PRODUCTION_URL.into(),
            token: None,
            timeout: Duration::from_secs(30),
            transfer_timeout: Duration::from_secs(600),
            max_retries: 3,
            retry_delay: Duration::from_millis(500),
            dry_run: false,
            observer: None,
        }
    }

    pub fn has_token(&self) -> bool {
        self.auth.is_some()
    }

    /// Writes recorded so far in dry-run mode.
    pub fn planned_requests(&self) -> Vec<PlannedRequest> {
        match &self.planned {
            Some(planned) => planned.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            None => Vec::new(),
        }
    }

    fn emit(&self, event: Event) {
        if let Some(observer) = &self.observer {
            observer(&event);
        }
    }

    fn url(&self, request: &Request<'_>) -> Result<Url, Error> {
        let mut url = self.base.clone();
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|_| Error::InvalidInput("the API URL cannot have a path".into()))?;
            for segment in request.path {
                // `.` and `..` are dropped by URL normalization and would address another endpoint.
                if segment.is_empty() || matches!(*segment, "." | "..") {
                    return Err(Error::InvalidInput(format!(
                        "invalid identifier '{segment}'"
                    )));
                }
                segments.push(segment);
            }
        }
        if !request.query.is_empty() {
            url.query_pairs_mut().extend_pairs(&request.query);
        }
        Ok(url)
    }

    /// Sends a request and decodes its JSON response.
    pub(crate) async fn fetch<T: DeserializeOwned>(
        &self,
        request: Request<'_>,
    ) -> Result<T, Error> {
        let path = request.path.join("/");
        if self.plan(&request)? {
            return Err(Error::DryRun);
        }
        let bytes = self.execute(request).await?;
        serde_json::from_slice(&bytes).map_err(|e| Error::Decode {
            path: format!("/{path}"),
            message: e.to_string(),
        })
    }

    /// Sends a request whose response has no content.
    pub(crate) async fn send(&self, request: Request<'_>) -> Result<(), Error> {
        if self.plan(&request)? {
            return Ok(());
        }
        self.execute(request).await.map(drop)
    }

    /// Records a write in dry-run mode. Returns whether it was recorded.
    fn plan(&self, request: &Request<'_>) -> Result<bool, Error> {
        let Some(planned) = self.planned.as_ref().filter(|_| request.write) else {
            return Ok(false);
        };
        let path = self.url(request)?.path().to_owned();
        let (body, files) = match &request.body {
            Body::Empty => (None, vec![]),
            Body::Json(value) => (Some(value.clone()), vec![]),
            Body::Bytes {
                content_type,
                bytes,
            } => (
                None,
                vec![json!({
                    "content_type": content_type,
                    "size": bytes.len(),
                    "sha512": sha512_hex(bytes),
                })],
            ),
            Body::Multipart { data, files } => (
                Some(data.clone()),
                files
                    .iter()
                    .map(|(part, file)| {
                        json!({
                            "part": part,
                            "file_name": file.file_name,
                            "size": file.bytes.len(),
                            "sha512": sha512_hex(&file.bytes),
                        })
                    })
                    .collect(),
            ),
        };
        let query = request.query.iter();
        planned
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(PlannedRequest {
                method: request.method.to_string(),
                path,
                query: query.map(|(k, v)| ((*k).to_owned(), v.clone())).collect(),
                body,
                files,
                required_scope: request.scope,
            });
        Ok(true)
    }

    async fn execute(&self, request: Request<'_>) -> Result<Vec<u8>, Error> {
        if request.write && self.auth.is_none() {
            return Err(Error::MissingToken {
                required_scope: request.scope,
            });
        }
        let url = self.url(&request)?;
        let method = request.method.to_string();
        let path = url.path().to_owned();
        let write = request.write;
        let timeout = match &request.body {
            Body::Bytes { .. } | Body::Multipart { .. } => self.transfer_timeout,
            _ => self.timeout,
        };
        // Shared buffers, so a retry does not copy the files again.
        let mut body = request.body;
        let form = match &mut body {
            Body::Multipart { data, files } => {
                let files = std::mem::take(files).into_iter();
                let files: Vec<_> = files
                    .map(|(part, file)| (part, file.file_name, Bytes::from(file.bytes)))
                    .collect();
                Some((data.to_string(), files))
            }
            _ => None,
        };

        let mut attempt = 0;
        loop {
            let mut builder = self
                .api
                .request(request.method.clone(), url.clone())
                .timeout(timeout);
            if let Some(auth) = &self.auth {
                builder = builder.header(AUTHORIZATION, auth.clone());
            }
            builder = match &body {
                Body::Json(value) => builder
                    .header(CONTENT_TYPE, "application/json")
                    .body(value.to_string()),
                Body::Bytes {
                    content_type,
                    bytes,
                } => builder
                    .header(CONTENT_TYPE, *content_type)
                    .body(bytes.clone()),
                _ => builder,
            };
            if let Some((data, files)) = &form {
                let data = Part::text(data.clone())
                    .mime_str("application/json")
                    .map_err(|e| Error::InvalidInput(e.to_string()))?;
                let mut form = Form::new().part("data", data);
                for (part, name, bytes) in files {
                    let file = Part::stream_with_length(bytes.clone(), bytes.len() as u64)
                        .file_name(name.clone())
                        .mime_str("application/octet-stream")
                        .map_err(|e| Error::InvalidInput(e.to_string()))?;
                    form = form.part(part.clone(), file);
                }
                builder = builder.multipart(form);
            }

            self.emit(Event::Request {
                method: method.clone(),
                url: url.to_string(),
            });
            let network_error = |e: reqwest::Error| Error::Network {
                method: method.clone(),
                path: path.clone(),
                timeout: e.is_timeout(),
                // A failed connection means the server never saw the request.
                outcome_unknown: write && !e.is_connect(),
                message: error_chain(e),
            };
            let (error, wait) = match builder.send().await {
                Err(e) => {
                    let retry = !write || e.is_connect();
                    (
                        network_error(e),
                        retry.then(|| self.retry_delay * 2u32.pow(attempt.min(6))),
                    )
                }
                Ok(response) => {
                    let status = response.status();
                    let headers = response.headers().clone();
                    self.emit(Event::Response {
                        status: status.as_u16(),
                        ratelimit_remaining: header_u64(&headers, "x-ratelimit-remaining"),
                    });
                    let body = response.bytes().await;
                    if status.is_success() {
                        match body {
                            Ok(body) => return Ok(body.to_vec()),
                            Err(e) => (
                                network_error(e),
                                (!write).then(|| self.retry_delay * 2u32.pow(attempt.min(6))),
                            ),
                        }
                    } else {
                        let code = status.as_u16();
                        let retry_after = (code == 429).then(|| {
                            header_u64(&headers, RETRY_AFTER.as_str())
                                .or_else(|| header_u64(&headers, "x-ratelimit-reset"))
                                .unwrap_or(0)
                        });
                        let backoff = self.retry_delay * 2u32.pow(attempt.min(6));
                        let wait = match code {
                            // A rate-limited request was rejected before it was processed.
                            429 => Some(Duration::from_secs(retry_after.unwrap_or(0)).max(backoff)),
                            500 | 502 | 503 | 504 if !write => Some(backoff),
                            _ => None,
                        };
                        let error = api_error(
                            code,
                            &body.unwrap_or_default(),
                            &method,
                            &path,
                            request.scope,
                            retry_after,
                            write,
                        );
                        (error, wait)
                    }
                }
            };
            match wait {
                Some(wait) if attempt < self.max_retries && wait <= MAX_WAIT => {
                    attempt += 1;
                    self.emit(Event::Retry {
                        reason: error.to_string(),
                        wait,
                        attempt,
                    });
                    tokio::time::sleep(wait).await;
                }
                _ => return Err(error),
            }
        }
    }

    /// Downloads `url` into `path`, replacing it. The token is never sent to the file host.
    pub async fn download(&self, url: &str, path: &Path) -> Result<Download, Error> {
        let url = Url::parse(url)
            .map_err(|e| Error::InvalidInput(format!("invalid download URL: {e}")))?;
        require_secure(&url)?;
        let mut attempt = 0;
        loop {
            let error = match self.download_once(&url, path).await {
                Ok(download) => return Ok(download),
                Err(error) => error,
            };
            let transient = match &error {
                Error::Network { .. } => true,
                Error::Api(e) => matches!(e.status, 429 | 500 | 502 | 503 | 504),
                _ => false,
            };
            if !transient || attempt >= self.max_retries {
                return Err(error);
            }
            let wait = self.retry_delay * 2u32.pow(attempt.min(6));
            attempt += 1;
            self.emit(Event::Retry {
                reason: error.to_string(),
                wait,
                attempt,
            });
            tokio::time::sleep(wait).await;
        }
    }

    async fn download_once(&self, url: &Url, path: &Path) -> Result<Download, Error> {
        let network = |e: reqwest::Error| Error::Network {
            method: "GET".into(),
            path: url.path().into(),
            timeout: e.is_timeout(),
            outcome_unknown: false,
            message: error_chain(e),
        };
        let io = |e: std::io::Error| Error::Io(format!("cannot write {}: {e}", path.display()));
        self.emit(Event::Request {
            method: "GET".into(),
            url: url.to_string(),
        });
        let mut response = self
            .cdn
            .get(url.clone())
            .timeout(self.transfer_timeout)
            .send()
            .await
            .map_err(network)?;
        let status = response.status();
        self.emit(Event::Response {
            status: status.as_u16(),
            ratelimit_remaining: None,
        });
        if !status.is_success() {
            let body = response.bytes().await.unwrap_or_default();
            let code = status.as_u16();
            return Err(api_error(code, &body, "GET", url.path(), None, None, false));
        }
        let mut file = std::fs::File::create(path).map_err(io)?;
        let (mut size, mut hasher) = (0, Sha512::new());
        while let Some(chunk) = response.chunk().await.map_err(network)? {
            file.write_all(&chunk).map_err(io)?;
            hasher.update(&chunk);
            size += chunk.len() as u64;
        }
        file.flush().map_err(io)?;
        Ok(Download {
            size,
            sha512: hex(&hasher.finalize()),
        })
    }
}

fn header_u64(headers: &HeaderMap, name: &str) -> Option<u64> {
    headers.get(name)?.to_str().ok()?.trim().parse().ok()
}

fn error_chain(error: reqwest::Error) -> String {
    let error = error.without_url();
    let mut message = error.to_string();
    let mut source = std::error::Error::source(&error);
    while let Some(cause) = source {
        let cause_text = cause.to_string();
        if !message.contains(&cause_text) {
            message = format!("{message}: {cause_text}");
        }
        source = cause.source();
    }
    message
}

fn api_error(
    status: u16,
    body: &[u8],
    method: &str,
    path: &str,
    required_scope: Option<&'static str>,
    retry_after: Option<u64>,
    write: bool,
) -> Error {
    let parsed: Option<Value> = serde_json::from_slice(body).ok();
    let text = |key: &str| {
        let value = parsed.as_ref()?.get(key)?;
        value.as_str().map(str::to_owned)
    };
    let description = text("description").or_else(|| {
        let raw = String::from_utf8_lossy(body);
        let raw = raw.trim();
        // Proxies answer with HTML pages, which are useless in an error message.
        let useful = parsed.is_none() && !raw.is_empty() && !raw.starts_with('<');
        useful.then(|| raw.chars().take(300).collect())
    });
    Error::Api(Box::new(ApiError {
        status,
        error: text("error"),
        description,
        details: parsed.as_ref().and_then(|v| v.get("details")).cloned(),
        method: method.to_owned(),
        path: path.to_owned(),
        required_scope,
        retry_after,
        outcome_unknown: write && status >= 500,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_debug_is_redacted() {
        let token = Token::new(" mrp_secret\n").unwrap();
        assert_eq!(token.expose(), "mrp_secret");
        assert!(!format!("{token:?}").contains("secret"));
        assert!(Token::new("  ").is_none());
    }

    #[test]
    fn insecure_urls_are_rejected() {
        for url in ["http://api.modrinth.com/v2", "ftp://x", "https://u:p@x/v2"] {
            assert!(Client::builder("t").base_url(url).build().is_err(), "{url}");
        }
        assert!(
            Client::builder("t")
                .base_url("http://127.0.0.1:1/v2")
                .build()
                .is_ok()
        );
    }

    #[test]
    fn path_segments_are_encoded_and_checked() {
        let client = Client::builder("t").build().unwrap();
        let url = client.url(&Request::get(&["project", "a/b?c"])).unwrap();
        assert_eq!(url.path(), "/v2/project/a%2Fb%3Fc");
        for bad in ["", ".", ".."] {
            assert!(client.url(&Request::get(&["project", bad])).is_err());
        }
    }
}
