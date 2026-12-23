//! The outbound request gate (T5.001). Loopback servers only: nothing here contacts GitHub.

use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use ticad_core::jobs::{JobClass, Jobs};
use ticad_fetch::testserver::{Reply, TestServer};
use ticad_fetch::{release_url, Feature, FeatureSetting, FetchError, Gate, Request, RequestLog};

/// A temporary directory removed on drop.
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Tmp {
        let dir = std::env::temp_dir().join(format!("ticad-fetch-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Tmp(dir)
    }

    fn gate(&self, jobs: Arc<Jobs>) -> Gate {
        Gate::new(jobs, RequestLog::new(self.0.join("state/request-log.tsv")))
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn on(endpoint: impl Into<String>) -> FeatureSetting {
    FeatureSetting { enabled: true, endpoints: vec![endpoint.into()] }
}

fn run(gate: &Gate, feature: Feature, request: Request) -> Result<Vec<u8>, FetchError> {
    gate.fetch(feature, request)?.wait().map(|r| r.body)
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn gate_refuses_when_feature_disabled() {
    let tmp = Tmp::new("disabled");
    let server = TestServer::start();
    let gate = tmp.gate(Arc::new(Jobs::new(2)));
    for feature in Feature::ALL {
        // Never set, then set to off with an endpoint configured.
        assert_eq!(run(&gate, feature, Request::get("")), Err(FetchError::Disabled(feature)));
        gate.set(feature, FeatureSetting { enabled: false, endpoints: vec![server.url()] });
        assert_eq!(run(&gate, feature, Request::get("")), Err(FetchError::Disabled(feature)));
        let direct = Request::get(format!("{}/x", server.url()));
        assert_eq!(run(&gate, feature, direct), Err(FetchError::Disabled(feature)));
    }
    assert!(server.received().is_empty());
    assert!(gate.log().entries().unwrap().is_empty());
}

#[test]
fn gate_refuses_without_endpoint() {
    let tmp = Tmp::new("endpoint");
    let server = TestServer::start();
    let gate = tmp.gate(Arc::new(Jobs::new(2)));
    for feature in Feature::ALL.into_iter().filter(|f| *f != Feature::UpdateCheck) {
        for endpoints in [vec![], vec![String::new()]] {
            gate.set(feature, FeatureSetting { enabled: true, endpoints });
            let request = Request::get(format!("{}/x", server.url()));
            assert_eq!(run(&gate, feature, request), Err(FetchError::NoEndpoint(feature)));
        }
    }
    // An address off the configured endpoint is refused too.
    gate.set(Feature::PartProvider, on("http://127.0.0.1:1"));
    let request = Request::get(format!("{}/x", server.url()));
    assert_eq!(run(&gate, Feature::PartProvider, request), Err(FetchError::OutsideEndpoint));
    assert!(server.received().is_empty());
    assert!(gate.log().entries().unwrap().is_empty());
}

#[test]
fn gate_logs_every_request() {
    let tmp = Tmp::new("log");
    let server = TestServer::start();
    server.route("/releases", Reply::ok("[]"));
    server.route("/usage", Reply::ok("ok"));
    server.route("/moved", Reply::status(302).header("Location", "/releases"));
    let gate = tmp.gate(Arc::new(Jobs::new(2)));
    gate.set(Feature::UpdateCheck, on(format!("{}/releases", server.url())));
    gate.set(Feature::UsageData, on(format!("{}/usage", server.url())));
    gate.set(Feature::PackageRepository, on(server.url()));

    assert_eq!(run(&gate, Feature::UpdateCheck, Request::get("")).unwrap(), b"[]");
    let post = Request::post("", "12345").header("X-Token", "secret");
    assert_eq!(run(&gate, Feature::UsageData, post).unwrap(), b"ok");
    assert_eq!(run(&gate, Feature::PackageRepository, Request::get("missing?q=private")), Err(FetchError::Unreachable));
    // Each hop of a redirect is a request.
    assert_eq!(run(&gate, Feature::PackageRepository, Request::get("moved")).unwrap(), b"[]");

    let received = server.received();
    assert_eq!(received.len(), 5);
    assert_eq!((received[1].method.as_str(), received[1].body.as_slice()), ("POST", &b"12345"[..]));
    assert_eq!(received[1].header("x-token"), Some("secret"));
    assert_eq!(received[0].header("user-agent"), Some(concat!("ticad/", env!("CARGO_PKG_VERSION"))));

    let host = server.url().replace("http://", "");
    let entries = gate.log().entries().unwrap();
    let got: Vec<_> = entries.iter().map(|e| (e.feature, e.host.as_str(), e.bytes)).collect();
    let h = host.as_str();
    assert_eq!(
        got,
        [
            (Feature::UpdateCheck, h, 2),
            (Feature::UsageData, h, 7),
            (Feature::PackageRepository, h, 0),
            (Feature::PackageRepository, h, 0),
            (Feature::PackageRepository, h, 2),
        ]
    );
    assert!(entries.iter().all(|e| e.time.len() == 20 && e.time.ends_with('Z')));
    let text = std::fs::read_to_string(gate.log().path()).unwrap();
    assert!(!text.contains("secret") && !text.contains("private"), "{text}");

    // A request that cannot be built is neither sent nor logged.
    let bad = Request::get("").header("X-Token", "a\nb");
    assert_eq!(run(&gate, Feature::UsageData, bad), Err(FetchError::InvalidRequest));
    assert_eq!(server.received().len(), 5);
    assert_eq!(gate.log().entries().unwrap().len(), 5);

    // A log that cannot be written stops the request before it is sent.
    let gate = Gate::new(Arc::new(Jobs::new(2)), RequestLog::new(&tmp.0));
    gate.set(Feature::UpdateCheck, on(format!("{}/releases", server.url())));
    assert!(matches!(run(&gate, Feature::UpdateCheck, Request::get("")), Err(FetchError::Log(_))));
    assert_eq!(server.received().len(), 5);
}

#[test]
fn gate_request_is_cancellable() {
    let tmp = Tmp::new("cancel");
    let server = TestServer::start();
    server.route("/slow", Reply::hang());
    let jobs = Arc::new(Jobs::new(1));
    let gate = tmp.gate(jobs.clone());
    gate.set(Feature::ComponentDatabase, on(server.url()));
    let slow = || Request::get("slow").timeout(Duration::from_secs(60));
    let start = Instant::now();

    let pending = gate.fetch(Feature::ComponentDatabase, slow()).unwrap();
    wait_for("the request", || server.received().len() == 1);
    assert!(pending.try_result().is_none(), "fetch must not wait for the reply");
    // A waiting request gives its worker, the only one here, to a higher class.
    let urgent = jobs.spawn(JobClass::Interactive, "urgent", |_| 7);
    assert_eq!(urgent.recv_timeout(Duration::from_secs(10)).unwrap().unwrap(), 7);
    pending.cancel();
    assert_eq!(pending.wait().err(), Some(FetchError::Cancelled));
    // The job ends without waiting for the timeout, and what was sent is logged.
    wait_for("the job to end", || jobs.list().is_empty());
    assert_eq!(gate.log().entries().unwrap().len(), 1);

    // Cancelling through the job list, as the status bar does, works too.
    let pending = gate.fetch(Feature::ComponentDatabase, slow()).unwrap();
    wait_for("the request", || server.received().len() == 2);
    assert!(jobs.cancel(&jobs.list()[0].key));
    assert_eq!(pending.wait().err(), Some(FetchError::Cancelled));
    assert_eq!(gate.log().entries().unwrap().len(), 2);
    assert!(start.elapsed() < Duration::from_secs(30));
}

#[test]
fn gate_maps_404_403_429_timeout_and_refused_connection_to_unreachable() {
    let tmp = Tmp::new("unreachable");
    let server = TestServer::start();
    for status in [404, 403, 429, 500] {
        server.route(&format!("/{status}"), Reply::status(status));
    }
    server.route("/hang", Reply::hang());
    server.route("/big", Reply::ok("0123456789"));
    let gate = tmp.gate(Arc::new(Jobs::new(2)));
    gate.set(Feature::PartProvider, on(server.url()));
    let get = |path: &str| run(&gate, Feature::PartProvider, Request::get(path).timeout(Duration::from_millis(500)));
    for path in ["404", "403", "429", "hang"] {
        assert_eq!(get(path), Err(FetchError::Unreachable), "{path}");
    }
    // Other failures stay distinct.
    assert_eq!(get("500"), Err(FetchError::Status(500)));
    let big = Request::get("big").limit(4);
    assert_eq!(run(&gate, Feature::PartProvider, big), Err(FetchError::TooLarge));

    // A port that nothing listens on.
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    gate.set(Feature::PartProvider, on(format!("http://127.0.0.1:{port}")));
    assert_eq!(get(""), Err(FetchError::Unreachable));
    assert_eq!(gate.log().entries().unwrap().len(), 7);
}

#[test]
fn only_built_in_endpoint_is_the_release_address() {
    assert_eq!(release_url(), "https://api.github.com/repos/Derrick-Derrickson/ticad/releases");
    // Only the update check works with nothing configured; it is not fetched here.
    let tmp = Tmp::new("builtin");
    let gate = tmp.gate(Arc::new(Jobs::new(1)));
    for feature in Feature::ALL.into_iter().filter(|f| *f != Feature::UpdateCheck) {
        gate.set(feature, FeatureSetting { enabled: true, endpoints: vec![] });
        assert_eq!(run(&gate, feature, Request::get("")), Err(FetchError::NoEndpoint(feature)));
    }
    gate.set(Feature::UpdateCheck, FeatureSetting { enabled: true, endpoints: vec![] });
    let elsewhere = Request::get("https://example.com/");
    assert_eq!(run(&gate, Feature::UpdateCheck, elsewhere), Err(FetchError::OutsideEndpoint));

    // No other address is written into the crate's sources outside its unit tests, and the
    // repository is named by the package metadata alone.
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    for file in ["lib.rs", "feature.rs", "log.rs", "testserver.rs"] {
        let text = std::fs::read_to_string(src.join(file)).unwrap();
        let code = text.split("#[cfg(test)]\nmod tests").next().unwrap();
        for line in code.lines().map(str::trim).filter(|l| !l.starts_with("//")) {
            for (i, _) in line.match_indices("://") {
                let after = &line[i + 3..];
                let fixed = after.starts_with(|c: char| c.is_ascii_alphanumeric());
                assert!(!fixed, "{file}: built-in address: {line}");
            }
            assert!(!line.contains("Derrickson"), "{file}: {line}");
        }
    }
}
