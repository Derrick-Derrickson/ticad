//! Tests of the co-editing test kit in `support/` (ARCH_NET_003).

mod support;

use std::collections::BTreeMap;
use std::net::{SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use support::netem::{Link, Relay};
use support::procs::{Harness, Proc, TempDir, request, ticad_bin};

/// A UDP echo server that counts what reaches it.
struct Echo {
    addr: SocketAddr,
    count: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Echo {
    fn start() -> Echo {
        let socket = UdpSocket::bind("127.0.0.1:0").expect("bind echo");
        socket.set_read_timeout(Some(Duration::from_millis(20))).expect("timeout");
        let addr = socket.local_addr().expect("address");
        let count = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (c, s) = (count.clone(), stop.clone());
        let thread = thread::spawn(move || {
            let mut buf = [0u8; 64];
            while !s.load(Ordering::Relaxed) {
                if let Ok((n, from)) = socket.recv_from(&mut buf) {
                    c.fetch_add(1, Ordering::Relaxed);
                    let _ = socket.send_to(&buf[..n], from);
                }
            }
        });
        Echo { addr, count, stop, thread: Some(thread) }
    }
}

impl Drop for Echo {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn client(relay: &Relay) -> UdpSocket {
    let socket = UdpSocket::bind("127.0.0.1:0").expect("bind client");
    socket.connect(relay.addr()).expect("connect");
    socket
}

/// Send the numbers `0..n`, one each `gap`, and return the echoed ones in order of arrival with
/// their round-trip times. Listens until nothing has arrived for `quiet`.
fn exchange(socket: &UdpSocket, n: u32, gap: Duration, quiet: Duration) -> Vec<(u32, Duration)> {
    socket.set_read_timeout(Some(Duration::from_millis(1))).expect("timeout");
    let mut sent = Vec::new();
    let mut got = Vec::new();
    let mut buf = [0u8; 4];
    let mut last = Instant::now();
    while sent.len() < n as usize || last.elapsed() < quiet {
        if sent.len() < n as usize && sent.last().is_none_or(|t: &Instant| t.elapsed() >= gap) {
            let i = sent.len() as u32;
            sent.push(Instant::now());
            socket.send(&i.to_le_bytes()).expect("send");
            last = Instant::now();
        }
        if socket.recv(&mut buf).is_ok() {
            let i = u32::from_le_bytes(buf);
            got.push((i, sent[i as usize].elapsed()));
            last = Instant::now();
        }
    }
    got
}

#[test]
fn netem_applies_configured_delay_and_loss() {
    const DELAY: Duration = Duration::from_millis(40);
    const N: u32 = 400;
    let run = || {
        let echo = Echo::start();
        let link = Link { delay: DELAY, loss: 0.2, ..Link::default() };
        let relay = Relay::start(echo.addr, link, 0x0251).expect("relay");
        let got = exchange(&client(&relay), N, Duration::from_millis(1), Duration::from_millis(500));
        (got, echo.count.load(Ordering::Relaxed), relay.stats())
    };
    let (got, reached, stats) = run();

    // Delay: never less than two one-way delays, and typically not much more.
    let mut round_trips: Vec<Duration> = got.iter().map(|g| g.1).collect();
    round_trips.sort_unstable();
    assert!(round_trips[0] >= 2 * DELAY, "fastest round trip {:?}", round_trips[0]);
    let median = round_trips[round_trips.len() / 2];
    assert!(median < 2 * DELAY + Duration::from_millis(200), "median round trip {median:?}");

    // Loss applies in each direction: about 80 % reach the echo and 64 % come back.
    let share = |k: u64| k as f64 / f64::from(N);
    assert!((share(reached) - 0.8).abs() < 0.06, "{reached} of {N} reached the echo");
    assert!((share(got.len() as u64) - 0.64).abs() < 0.07, "{} of {N} came back", got.len());
    assert_eq!(stats.lost, u64::from(N) - got.len() as u64);

    // The same seed loses the same packets.
    let (again, ..) = run();
    let numbers = |g: &[(u32, Duration)]| g.iter().map(|x| x.0).collect::<Vec<_>>();
    assert_eq!(numbers(&got), numbers(&again));
}

#[test]
fn netem_cut_stops_both_directions_until_restored() {
    let echo = Echo::start();
    let relay = Relay::start(echo.addr, Link::default(), 1).expect("relay");
    let socket = client(&relay);
    let run = || exchange(&socket, 10, Duration::from_millis(1), Duration::from_millis(200)).len();
    assert_eq!(run(), 10);
    relay.cut();
    assert_eq!(run(), 0);
    assert_eq!(echo.count.load(Ordering::Relaxed), 10);
    relay.restore();
    assert_eq!(run(), 10);
    assert_eq!(relay.stats().cut, 10);

    // A packet in flight when the link is cut is lost too.
    relay.set(Link { delay: Duration::from_millis(100), ..Link::default() });
    let received = relay.stats().received;
    socket.send(&0u32.to_le_bytes()).expect("send");
    while relay.stats().received == received {
        thread::sleep(Duration::from_millis(1));
    }
    relay.cut();
    relay.restore();
    thread::sleep(Duration::from_millis(200));
    assert_eq!(echo.count.load(Ordering::Relaxed), 20);
    assert_eq!(relay.stats().cut, 11);
}

#[test]
fn netem_jitter_keeps_order_and_reordering_breaks_it() {
    let echo = Echo::start();
    let jitter = Link { delay: Duration::from_millis(20), jitter: Duration::from_millis(15), ..Link::default() };
    let relay = Relay::start(echo.addr, jitter, 7).expect("relay");
    let socket = client(&relay);
    let run = || {
        let got = exchange(&socket, 100, Duration::from_millis(2), Duration::from_millis(400));
        got.into_iter().map(|g| g.0).collect::<Vec<u32>>()
    };
    assert_eq!(run(), (0..100).collect::<Vec<_>>());

    // The delay does vary. Packets this far apart cannot queue behind one another, so their round
    // trips spread over 10 to 70 ms.
    let spaced = exchange(&socket, 40, Duration::from_millis(40), Duration::from_millis(400));
    let fastest = spaced.iter().map(|g| g.1).min().expect("replies");
    let slowest = spaced.iter().map(|g| g.1).max().expect("replies");
    assert!(slowest - fastest >= Duration::from_millis(20), "round trips {fastest:?} to {slowest:?}");

    relay.set(Link { reorder: 0.2, reorder_by: Duration::from_millis(30), ..jitter });
    let got = run();
    assert!(!got.is_sorted(), "nothing was reordered");
    let mut all = got.clone();
    all.sort_unstable();
    assert_eq!(all, (0..100).collect::<Vec<_>>());
    assert!(relay.stats().held_back > 0);
}

#[test]
fn netem_gives_each_client_its_own_replies() {
    let echo = Echo::start();
    let relay = Relay::start(echo.addr, Link::default(), 1).expect("relay");
    let sockets = [client(&relay), client(&relay)];
    let mut got = BTreeMap::new();
    for (i, s) in sockets.iter().enumerate() {
        s.set_read_timeout(Some(Duration::from_secs(5))).expect("timeout");
        s.send(&[i as u8]).expect("send");
    }
    for (i, s) in sockets.iter().enumerate() {
        let mut buf = [9u8; 1];
        s.recv(&mut buf).expect("reply");
        got.insert(i, buf[0]);
    }
    assert_eq!(got, BTreeMap::from([(0, 0), (1, 1)]));
}

/// An empty two-layer board in a temporary directory.
fn new_board() -> (TempDir, PathBuf) {
    let dir = TempDir::new("board").expect("temporary directory");
    let board = dir.path().join("start.kicad_pcb");
    let out = Command::new(ticad_bin())
        .arg("new")
        .arg(&board)
        .args(["--outline", "0,0,50,30"])
        .output()
        .expect("run ticad new");
    assert!(out.status.success(), "ticad new: {}", String::from_utf8_lossy(&out.stderr));
    (dir, board)
}

#[test]
fn procs_start_and_stop_only_own_children() {
    let (_dir, board) = new_board();
    // Another ticad serve that the harness did not start.
    let other = TempDir::new("bystander").expect("temporary directory");
    let mut bystander = Proc::serve(other.path(), &board).expect("bystander");

    let mut h = Harness::start(3, &board).expect("start");
    let ids: Vec<u32> = h.procs.iter().map(Proc::id).collect();
    let ports: Vec<u16> = h.procs.iter().map(|p| p.port).collect();
    let mut distinct = ports.clone();
    distinct.push(bystander.port);
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(distinct.len(), 4, "each process has its own port");
    assert!(!ids.contains(&bystander.id()));
    for i in 0..3 {
        h.state(i).expect("serving");
    }

    h.stop().expect("stop");
    assert!(h.procs.iter_mut().all(|p| p.exited().is_some()));
    for port in ports {
        assert!(request(port, "@@rev").is_err(), "port {port} still answers");
    }
    let dir = h.dir().to_path_buf();
    drop(h);
    assert!(!dir.exists(), "the harness left {}", dir.display());

    assert!(bystander.exited().is_none(), "the bystander was stopped");
    request(bystander.port, "@@rev").expect("the bystander still answers");
}

#[test]
fn harness_board_hash_matches_saved_file_hash() {
    let (_dir, board) = new_board();
    let mut h = Harness::start(2, &board).expect("start");
    // Process 1 is edited before anything has read its board; the number must still move.
    h.send(1, "outline 0,0 70,40").expect("edit");
    let before = h.state(0).expect("state");
    let other = h.state(1).expect("state");
    assert_ne!(other.hash, before.hash, "the edit of process 1 did nothing");
    assert_eq!((before.seq, other.seq), (1, 2));

    let sent = Instant::now();
    let reply = h.send(0, "outline 0,0 60,40").expect("edit");
    let after = h.state(0).expect("state");
    h.record("edit", sent.elapsed());
    assert_ne!(after.hash, before.hash, "the edit did nothing: {reply}");
    assert_eq!(after.seq, before.seq + 1);
    // The other process has its own board.
    assert_eq!(h.state(1).expect("state"), other);

    let reply = h.send(0, "save").expect("save");
    let file = std::fs::read(&h.procs[0].board).expect("read the saved board");
    assert_eq!(h.state(0).expect("state").hash, ticad_project::board_hash(&file), "{reply}");
    assert_eq!(h.state(0).expect("state"), after, "saving does not change the board");

    // A script is one request per line.
    let replies = h.script(1, &["outline 0,0 80,40", "outline 0,0 90,40", "save"]).expect("script");
    assert_eq!(replies.len(), 3);
    assert_eq!(h.state(1).expect("state").seq, other.seq + 2);
    let file = std::fs::read(&h.procs[1].board).expect("read the saved board");
    assert_eq!(h.state(1).expect("state").hash, ticad_project::board_hash(&file));

    // wait_for polls until its condition holds, and gives up at the timeout.
    let mut polls = 0;
    let waited = h.wait_for("the third poll", Duration::from_secs(10), |_| {
        polls += 1;
        Ok(polls == 3)
    });
    assert!(waited.is_ok() && polls == 3, "{waited:?} after {polls} polls");
    let err = h.wait_for("nothing", Duration::from_millis(20), |_| Ok(false)).expect_err("timeout");
    assert!(err.contains("waiting for nothing"), "{err}");

    for ms in [30, 10, 20] {
        h.record("set", Duration::from_millis(ms));
    }
    assert_eq!(h.percentile("set", 50.0), Some(Duration::from_millis(20)));
    assert_eq!(h.percentile("set", 100.0), Some(Duration::from_millis(30)));
    assert_eq!(h.samples("edit").len(), 1);
    assert_eq!(h.percentile("none", 50.0), None);
    h.stop().expect("stop");
}
