//! The outbound request gate (ARCH_UI_015): the only place ticad makes outbound HTTP requests on
//! its own behalf. `scripts/net_lint.py` keeps other crates from opening their own clients.
//!
//! [`Gate::fetch`] refuses unless the feature's preference is on and an endpoint is configured.
//! An accepted request runs as a background job on the worker pool, has a timeout, can be
//! cancelled, and is appended to the [`RequestLog`]. Nothing here blocks the calling thread except
//! [`Pending::wait`], which the UI thread must not call (UIG-107): it polls [`Pending::try_result`].

mod feature;
mod log;
#[cfg(any(test, feature = "testserver"))]
pub mod testserver;

pub use feature::{release_url, Feature, FeatureSetting};
pub use log::{Entry, RequestLog};

use std::fmt;
use std::io::Read;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use ticad_core::jobs::{JobClass, JobCtx, JobHandle, Jobs};
use ureq::http;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_LIMIT: u64 = 64 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;
/// The client name sent with every request: the ticad version and nothing else.
const USER_AGENT: &str = concat!("ticad/", env!("CARGO_PKG_VERSION"));

/// What to request. The address must be on a configured endpoint of the feature.
#[derive(Clone, Debug)]
pub struct Request {
    url: String,
    body: Option<Vec<u8>>,
    headers: Vec<(String, String)>,
    timeout: Duration,
    limit: u64,
}

impl Request {
    /// A GET. `url` is empty for the first configured endpoint itself, a path or `?query` below
    /// it, or a full address with the same scheme, host and port as a configured endpoint.
    pub fn get(url: impl Into<String>) -> Request {
        Request {
            url: url.into(),
            body: None,
            headers: Vec::new(),
            timeout: DEFAULT_TIMEOUT,
            limit: DEFAULT_LIMIT,
        }
    }

    /// A POST of `body`; `url` as for [`Request::get`]. Redirects are not followed.
    pub fn post(url: impl Into<String>, body: impl Into<Vec<u8>>) -> Request {
        Request { body: Some(body.into()), ..Request::get(url) }
    }

    /// Add a header. Headers are not logged, and are dropped on a redirect to another origin.
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Request {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// Time allowed for the whole exchange, redirects included (default 30 s).
    pub fn timeout(mut self, timeout: Duration) -> Request {
        self.timeout = timeout;
        self
    }

    /// Largest reply body accepted (default 64 MiB).
    pub fn limit(mut self, bytes: u64) -> Request {
        self.limit = bytes;
        self
    }
}

/// A successful reply: a 2xx status, or 304 Not Modified.
#[derive(Clone, Debug)]
pub struct Response {
    pub status: u16,
    /// Names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FetchError {
    /// The preference that enables the feature is off.
    Disabled(Feature),
    /// No endpoint is configured for the feature.
    NoEndpoint(Feature),
    /// An address that is not a plain `http` or `https` address, or has credentials in it.
    InvalidUrl,
    /// The address is not on a configured endpoint of the feature.
    OutsideEndpoint,
    /// A header name or value that cannot be sent.
    InvalidRequest,
    /// Not found, forbidden, rate limited, timed out or no connection: callers treat it as no
    /// result.
    Unreachable,
    /// Any other unsuccessful status.
    Status(u16),
    /// The reply body is larger than the request's limit.
    TooLarge,
    Cancelled,
    /// The request log cannot be written, so nothing was sent.
    Log(String),
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FetchError::Disabled(x) => write!(f, "{} is turned off", x.id()),
            FetchError::NoEndpoint(x) => write!(f, "no endpoint is configured for {}", x.id()),
            FetchError::InvalidUrl => f.write_str("not a usable http or https address"),
            FetchError::OutsideEndpoint => f.write_str("address is not on a configured endpoint"),
            FetchError::InvalidRequest => f.write_str("request has an invalid header"),
            FetchError::Unreachable => f.write_str("unreachable"),
            FetchError::Status(s) => write!(f, "HTTP status {s}"),
            FetchError::TooLarge => f.write_str("reply is too large"),
            FetchError::Cancelled => f.write_str("cancelled"),
            FetchError::Log(e) => write!(f, "cannot write the request log: {e}"),
        }
    }
}

impl std::error::Error for FetchError {}

/// An address the gate accepts.
#[derive(Clone)]
struct Address {
    url: String,
    scheme: &'static str,
    host: String,
    port: Option<u16>,
}

impl Address {
    fn parse(url: &str) -> Result<Address, FetchError> {
        let uri: http::Uri = url.parse().map_err(|_| FetchError::InvalidUrl)?;
        let scheme = match uri.scheme_str() {
            Some("https") => "https",
            Some("http") => "http",
            _ => return Err(FetchError::InvalidUrl),
        };
        let authority = uri.authority().filter(|a| !a.as_str().contains('@'));
        let authority = authority.ok_or(FetchError::InvalidUrl)?;
        let host = authority.host().to_ascii_lowercase();
        if host.is_empty() {
            return Err(FetchError::InvalidUrl);
        }
        Ok(Address { url: url.to_owned(), scheme, host, port: authority.port_u16() })
    }

    fn same_origin(&self, o: &Address) -> bool {
        let default = if self.scheme == "https" { 443 } else { 80 };
        self.scheme == o.scheme
            && self.host == o.host
            && self.port.unwrap_or(default) == o.port.unwrap_or(default)
    }

    fn log_host(&self) -> String {
        match self.port {
            Some(p) => format!("{}:{p}", self.host),
            None => self.host.clone(),
        }
    }

    fn loopback(&self) -> bool {
        // A name such as `127.example.com` is not an address.
        let host = self.host.trim_start_matches('[').trim_end_matches(']');
        host == "localhost" || host.parse::<IpAddr>().is_ok_and(|a| a.is_loopback())
    }

    /// The target of a `Location` header received from this address.
    fn redirect(&self, location: &str) -> Result<Address, FetchError> {
        let origin = format!("{}://{}", self.scheme, self.log_host());
        let url = if absolute(location) {
            location.to_owned()
        } else if location.starts_with("//") {
            format!("{}:{location}", self.scheme)
        } else if location.starts_with('/') {
            format!("{origin}{location}")
        } else if location.starts_with('?') {
            let path = self.url.split(['?', '#']).next().unwrap_or_default();
            format!("{path}{location}")
        } else {
            let path = self.url.split(['?', '#']).next().unwrap_or_default();
            let dir = match path.rfind('/') {
                Some(i) if i >= self.scheme.len() + 3 => &path[..i],
                _ => path,
            };
            format!("{dir}/{location}")
        };
        let next = Address::parse(&url)?;
        if self.scheme == "https" && next.scheme != "https" {
            return Err(FetchError::InvalidUrl);
        }
        Ok(next)
    }
}

/// Whether `s` starts with a scheme, as opposed to holding `://` further on (in a query).
fn absolute(s: &str) -> bool {
    s.split_once("://").is_some_and(|(scheme, _)| !scheme.contains(['/', '?', '#']))
}

/// The address of `request` under the configured endpoints of `feature`.
fn resolve(feature: Feature, setting: &FeatureSetting, url: &str) -> Result<Address, FetchError> {
    if !setting.enabled {
        return Err(FetchError::Disabled(feature));
    }
    let mut endpoints: Vec<String> =
        setting.endpoints.iter().filter(|e| !e.trim().is_empty()).map(|e| e.trim().to_owned()).collect();
    if endpoints.is_empty() {
        endpoints.extend(feature.built_in_endpoint());
    }
    let first = endpoints.first().ok_or(FetchError::NoEndpoint(feature))?;
    if absolute(url) {
        let target = Address::parse(url)?;
        let configured = endpoints.iter().any(|e| Address::parse(e).is_ok_and(|e| e.same_origin(&target)));
        return if configured { Ok(target) } else { Err(FetchError::OutsideEndpoint) };
    }
    if url.is_empty() {
        Address::parse(first)
    } else if url.starts_with('?') {
        Address::parse(&format!("{first}{url}"))
    } else {
        Address::parse(&format!("{}/{}", first.trim_end_matches('/'), url.trim_start_matches('/')))
    }
}

/// The request on the wire, for the log.
struct Flight {
    host: String,
    bytes: u64,
}

struct Shared {
    log: RequestLog,
    settings: Mutex<[FeatureSetting; Feature::ALL.len()]>,
    next: AtomicUsize,
}

impl Shared {
    fn setting(&self, feature: Feature) -> FeatureSetting {
        self.settings.lock().unwrap()[feature as usize].clone()
    }
}

/// What the job and its I/O thread share about one request.
struct Call {
    shared: Arc<Shared>,
    feature: Feature,
    cancel: Arc<AtomicBool>,
    flight: Mutex<Option<Flight>>,
}

impl Call {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    /// Log the request on the wire, once: whoever gets here first writes it.
    fn record(&self) {
        if let Some(f) = self.flight.lock().unwrap().take() {
            // The log was opened before sending; a failure now cannot unsend the request.
            let _ = self.shared.log.append(self.feature, &f.host, f.bytes);
        }
    }

    fn count(&self, bytes: usize) {
        if let Some(f) = self.flight.lock().unwrap().as_mut() {
            f.bytes += bytes as u64;
        }
    }

    /// One exchange per hop, following redirects of a GET.
    fn exchange(&self, mut request: Request, mut address: Address) -> Result<Response, FetchError> {
        let deadline = Instant::now().checked_add(request.timeout);
        for _ in 0..=MAX_REDIRECTS {
            // The preference may have been turned off while the job was queued.
            if !self.shared.setting(self.feature).enabled {
                return Err(FetchError::Disabled(self.feature));
            }
            let left = deadline.map_or(request.timeout, |d| d.saturating_duration_since(Instant::now()));
            if left.is_zero() {
                return Err(FetchError::Unreachable);
            }
            self.shared.log.open().map_err(|e| FetchError::Log(e.to_string()))?;
            let result = self.hop(&request, &address, left);
            self.record();
            match result? {
                Hop::Done(response) => return Ok(response),
                Hop::Redirect(status, location) => {
                    if request.body.is_some() {
                        return Err(FetchError::Status(status));
                    }
                    let next = address.redirect(&location)?;
                    if !next.same_origin(&address) {
                        request.headers.clear();
                    }
                    address = next;
                }
            }
        }
        Err(FetchError::Unreachable)
    }

    fn hop(&self, request: &Request, address: &Address, timeout: Duration) -> Result<Hop, FetchError> {
        // Certificates are checked: the defaults of ureq (rustls with the web PKI roots).
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_global(Some(timeout))
            .user_agent(USER_AGENT);
        // A proxy from the environment must not see loopback requests.
        let config = if address.loopback() { config.proxy(None) } else { config };
        let agent: ureq::Agent = config.build().into();
        let mut builder = http::Request::builder()
            .method(if request.body.is_some() { "POST" } else { "GET" })
            .uri(&address.url);
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        // Built before the request counts as sent: one that cannot be built is not logged.
        let body = request.body.clone().unwrap_or_default();
        let bytes = body.len() as u64;
        let message = builder.body(body).map_err(|_| FetchError::InvalidRequest)?;
        {
            // Under the lock that `record` takes, so a cancelled request is either not sent or
            // is logged.
            let mut flight = self.flight.lock().unwrap();
            if self.cancelled() {
                return Err(FetchError::Cancelled);
            }
            *flight = Some(Flight { host: address.log_host(), bytes });
        }
        let reply = if request.body.is_some() {
            agent.run(message)
        } else {
            agent.run(message.map(|_| ()))
        }
        .map_err(|_| FetchError::Unreachable)?;
        let status = reply.status().as_u16();
        let headers: Vec<(String, String)> = reply
            .headers()
            .iter()
            .map(|(n, v)| (n.as_str().to_owned(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
            .collect();
        match status {
            200..=299 | 304 => {}
            301 | 302 | 303 | 307 | 308 => {
                let location = headers.iter().find(|(n, _)| n == "location");
                return location
                    .map(|(_, l)| Hop::Redirect(status, l.clone()))
                    .ok_or(FetchError::Status(status));
            }
            403 | 404 | 429 => return Err(FetchError::Unreachable),
            _ => return Err(FetchError::Status(status)),
        }
        let mut reader = reply.into_body().into_reader();
        let mut body = Vec::new();
        let mut chunk = [0; 16 * 1024];
        loop {
            if self.cancelled() {
                return Err(FetchError::Cancelled);
            }
            let n = reader.read(&mut chunk).map_err(|_| FetchError::Unreachable)?;
            if n == 0 {
                return Ok(Hop::Done(Response { status, headers, body }));
            }
            self.count(n);
            if (body.len() + n) as u64 > request.limit {
                return Err(FetchError::TooLarge);
            }
            body.extend_from_slice(&chunk[..n]);
        }
    }
}

enum Hop {
    Done(Response),
    Redirect(u16, String),
}

/// The job: the blocking exchange runs on its own thread, so the job can be cancelled while it
/// waits and can give its worker to higher job classes.
fn run_job(ctx: &JobCtx, call: Arc<Call>, request: Request, address: Address) -> Result<Response, FetchError> {
    if call.cancelled() || ctx.cancelled() {
        return Err(FetchError::Cancelled);
    }
    ctx.progress(0, 1);
    let (tx, rx) = mpsc::channel();
    let io = call.clone();
    std::thread::Builder::new()
        .name("ticad-fetch".into())
        .spawn(move || {
            let _ = tx.send(io.exchange(request, address));
        })
        .map_err(|_| FetchError::Unreachable)?;
    loop {
        if call.cancelled() || ctx.cancelled() {
            // The abandoned thread ends at the next chunk or at the request's timeout.
            call.cancel.store(true, Ordering::Release);
            call.record();
            return Err(FetchError::Cancelled);
        }
        match rx.recv_timeout(Duration::from_millis(10)) {
            Ok(result) => {
                ctx.progress(1, 1);
                return result;
            }
            Err(RecvTimeoutError::Timeout) => {
                // A scope runs waiting higher-class jobs on this worker before its task.
                if ctx.should_yield() {
                    ctx.scope(|s| s.spawn(|| {}));
                }
            }
            Err(RecvTimeoutError::Disconnected) => return Err(FetchError::Unreachable),
        }
    }
}

/// The gate. Every feature starts off with nothing configured; the application copies the user's
/// preferences in with [`Gate::set`] at start and whenever they change.
pub struct Gate {
    jobs: Arc<Jobs>,
    shared: Arc<Shared>,
}

impl Gate {
    /// `jobs` is the process's worker pool.
    pub fn new(jobs: Arc<Jobs>, log: RequestLog) -> Gate {
        let shared = Shared { log, settings: Default::default(), next: AtomicUsize::new(0) };
        Gate { jobs, shared: Arc::new(shared) }
    }

    pub fn set(&self, feature: Feature, setting: FeatureSetting) {
        self.shared.settings.lock().unwrap()[feature as usize] = setting;
    }

    pub fn log(&self) -> &RequestLog {
        &self.shared.log
    }

    /// Start `request` for `feature`. Returns at once: a refusal, or a handle on the job.
    pub fn fetch(&self, feature: Feature, request: Request) -> Result<Pending, FetchError> {
        let address = resolve(feature, &self.shared.setting(feature), &request.url)?;
        let cancel = Arc::new(AtomicBool::new(false));
        let call = Arc::new(Call {
            shared: self.shared.clone(),
            feature,
            cancel: cancel.clone(),
            flight: Mutex::new(None),
        });
        let n = self.shared.next.fetch_add(1, Ordering::Relaxed);
        let key = format!("fetch.{}.{n}", feature.id());
        let title = format!("{}: {}", feature.id(), address.log_host());
        let job = self
            .jobs
            .spawn_titled(JobClass::Background, key, title, move |ctx| run_job(ctx, call, request, address));
        Ok(Pending { job, cancel })
    }
}

/// A request that was accepted. Dropping it does not cancel the request.
pub struct Pending {
    job: JobHandle<Result<Response, FetchError>>,
    cancel: Arc<AtomicBool>,
}

impl Pending {
    /// Stop the request; its result is then [`FetchError::Cancelled`].
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    /// The result if there is one, without waiting. It is delivered once.
    pub fn try_result(&self) -> Option<Result<Response, FetchError>> {
        if self.cancel.load(Ordering::Acquire) {
            return Some(Err(FetchError::Cancelled));
        }
        // A panicked job is no result.
        self.job.try_recv().map(|r| r.unwrap_or(Err(FetchError::Unreachable)))
    }

    /// Wait for the result. Never call from the UI thread or from a job on the worker pool.
    pub fn wait(self) -> Result<Response, FetchError> {
        loop {
            if self.cancel.load(Ordering::Acquire) {
                return Err(FetchError::Cancelled);
            }
            if let Some(r) = self.job.recv_timeout(Duration::from_millis(10)) {
                return r.unwrap_or(Err(FetchError::Unreachable));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(endpoint: &str) -> FeatureSetting {
        FeatureSetting { enabled: true, endpoints: vec![endpoint.into()] }
    }

    #[test]
    fn requests_stay_on_a_configured_origin() {
        let s = on("https://repo.example/index/");
        let url = |u: &str| resolve(Feature::PackageRepository, &s, u).map(|a| a.url);
        assert_eq!(url("").unwrap(), "https://repo.example/index/");
        assert_eq!(url("a.json").unwrap(), "https://repo.example/index/a.json");
        assert_eq!(url("//other.example/x").unwrap(), "https://repo.example/index/other.example/x");
        assert_eq!(url("https://REPO.example:443/b").unwrap(), "https://REPO.example:443/b");
        assert_eq!(url("s?q=http://x").unwrap(), "https://repo.example/index/s?q=http://x");
        for other in ["https://other.example/", "http://repo.example/", "https://repo.example:8443/"] {
            assert_eq!(url(other).err(), Some(FetchError::OutsideEndpoint), "{other}");
        }
        assert_eq!(url("https://user@repo.example/").err(), Some(FetchError::InvalidUrl));
        assert_eq!(
            resolve(Feature::PartProvider, &on("file:///etc/passwd"), "").err(),
            Some(FetchError::InvalidUrl)
        );
    }

    #[test]
    fn the_update_check_falls_back_to_the_release_address() {
        let s = FeatureSetting { enabled: true, endpoints: vec![] };
        let url = resolve(Feature::UpdateCheck, &s, "").map(|a| a.url);
        assert_eq!(url, Ok(release_url()));
    }

    #[test]
    fn only_loopback_addresses_skip_the_proxy() {
        let loopback = |u: &str| Address::parse(u).unwrap().loopback();
        assert!(["http://127.0.0.1:1", "http://[::1]/", "http://LocalHost/"].into_iter().all(loopback));
        assert!(!["http://127.example.com/", "http://10.0.0.1/"].into_iter().any(loopback));
    }

    #[test]
    fn redirects_resolve_and_never_drop_tls() {
        let a = Address::parse("https://repo.example/a/b?c=1").unwrap();
        let to = |l: &str| a.redirect(l).map(|a| a.url);
        assert_eq!(to("d").unwrap(), "https://repo.example/a/d");
        assert_eq!(to("/d").unwrap(), "https://repo.example/d");
        assert_eq!(to("?c=2").unwrap(), "https://repo.example/a/b?c=2");
        assert_eq!(to("/d?n=http://x").unwrap(), "https://repo.example/d?n=http://x");
        assert_eq!(to("//cdn.example/d").unwrap(), "https://cdn.example/d");
        assert_eq!(to("http://repo.example/d").err(), Some(FetchError::InvalidUrl));
    }
}
