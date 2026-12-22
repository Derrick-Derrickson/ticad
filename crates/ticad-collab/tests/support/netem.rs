//! A userspace UDP relay on loopback that impairs the link between clients and one server: delay,
//! jitter, loss, reordering and a cut switch. It needs no root.
//!
//! What happens to a packet depends only on the seed, the client (in order of first packet), the
//! direction and the packet's number in that direction, so a run repeats under the same seed.
//! Arrival times still depend on the machine.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// How often a blocked receive looks for the stop flag.
const POLL: Duration = Duration::from_millis(20);

/// The impairment of both directions of the link. The default is a clean link.
#[derive(Clone, Copy, Debug, Default)]
pub struct Link {
    /// One-way delay.
    pub delay: Duration,
    /// Each packet's delay varies uniformly by up to this much either way. Jitter alone keeps the
    /// packets in order.
    pub jitter: Duration,
    /// Probability that a packet is lost.
    pub loss: f64,
    /// Probability that a packet is held back by `reorder_by`, so that later ones overtake it.
    pub reorder: f64,
    pub reorder_by: Duration,
}

/// What the relay has done with the packets of both directions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub received: u64,
    pub delivered: u64,
    pub lost: u64,
    /// Dropped because the link was cut, on arrival or in flight.
    pub cut: u64,
    pub held_back: u64,
}

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in `0.0..1.0`.
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// One direction of one client's traffic.
struct Lane {
    rng: Rng,
    /// The latest due time of a packet that was not held back.
    last_due: Option<Instant>,
}

impl Lane {
    fn new(seed: u64, number: u64) -> Lane {
        Lane { rng: Rng(Rng(seed ^ number).next()), last_due: None }
    }
}

struct Packet {
    due: Instant,
    number: u64,
    socket: Arc<UdpSocket>,
    /// The client to answer; `None` towards the server, whose socket is connected.
    to: Option<SocketAddr>,
    data: Vec<u8>,
}

impl PartialEq for Packet {
    fn eq(&self, other: &Self) -> bool {
        (self.due, self.number) == (other.due, other.number)
    }
}
impl Eq for Packet {}
impl PartialOrd for Packet {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Packet {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.due, self.number).cmp(&(other.due, other.number))
    }
}

#[derive(Default)]
struct State {
    link: Link,
    cut: bool,
    stop: bool,
    stats: Stats,
    queue: BinaryHeap<Reverse<Packet>>,
    number: u64,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Decide what happens to a packet that has just arrived, and queue it unless it is dropped.
    fn accept(&self, lane: &mut Lane, socket: &Arc<UdpSocket>, to: Option<SocketAddr>, data: &[u8]) {
        let now = Instant::now();
        let mut s = self.lock();
        s.stats.received += 1;
        // Always three draws, so that changing the link does not shift later decisions.
        let (loss, jitter, reorder) = (lane.rng.unit(), lane.rng.unit(), lane.rng.unit());
        if s.cut {
            s.stats.cut += 1;
            return;
        }
        let link = s.link;
        if loss < link.loss {
            s.stats.lost += 1;
            return;
        }
        let delay = (link.delay + link.jitter.mul_f64(2.0 * jitter)).saturating_sub(link.jitter);
        let mut due = now + delay;
        if reorder < link.reorder {
            s.stats.held_back += 1;
            due += link.reorder_by;
        } else {
            due = lane.last_due.map_or(due, |last| due.max(last));
            lane.last_due = Some(due);
        }
        s.number += 1;
        let number = s.number;
        s.queue.push(Reverse(Packet { due, number, socket: socket.clone(), to, data: data.to_vec() }));
        self.wake.notify_all();
    }

    /// Send each queued packet when it is due.
    fn deliver(&self) {
        let mut s = self.lock();
        while !s.stop {
            let now = Instant::now();
            let wait = match s.queue.peek() {
                Some(Reverse(p)) if p.due <= now => {
                    let Some(Reverse(p)) = s.queue.pop() else { continue };
                    // Sent under the lock, so nothing leaves after `cut` has returned.
                    let sent = match p.to {
                        Some(to) => p.socket.send_to(&p.data, to),
                        None => p.socket.send(&p.data),
                    };
                    if sent.is_ok() {
                        s.stats.delivered += 1;
                    }
                    continue;
                }
                Some(Reverse(p)) => p.due - now,
                None => POLL,
            };
            s = self.wake.wait_timeout(s, wait).unwrap_or_else(|p| p.into_inner()).0;
        }
    }

    fn stopped(&self) -> bool {
        self.lock().stop
    }
}

/// A running relay. Clients send to [`Relay::addr`]; the server sees one source address per client
/// and its replies go back to that client. Dropping the relay stops its threads.
pub struct Relay {
    addr: SocketAddr,
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

impl Relay {
    /// Relay between clients and `server`, on a loopback port the system picks.
    pub fn start(server: SocketAddr, link: Link, seed: u64) -> io::Result<Relay> {
        let front = Arc::new(UdpSocket::bind("127.0.0.1:0")?);
        front.set_read_timeout(Some(POLL))?;
        let addr = front.local_addr()?;
        let shared = Arc::new(Shared::default());
        shared.lock().link = link;
        let deliver = shared.clone();
        let receive = shared.clone();
        let threads = vec![
            thread::spawn(move || deliver.deliver()),
            thread::spawn(move || from_clients(&receive, &front, server, seed)),
        ];
        Ok(Relay { addr, shared, threads })
    }

    /// The address clients connect to instead of the server's.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Change the impairment for packets that arrive from now on.
    pub fn set(&self, link: Link) {
        self.shared.lock().link = link;
    }

    /// Cut the link: packets in flight, and packets that reach the relay before
    /// [`Relay::restore`], are lost.
    pub fn cut(&self) {
        let mut s = self.shared.lock();
        s.cut = true;
        s.stats.cut += s.queue.len() as u64;
        s.queue.clear();
    }

    pub fn restore(&self) {
        self.shared.lock().cut = false;
    }

    pub fn stats(&self) -> Stats {
        self.shared.lock().stats
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.wake.notify_all();
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

/// Receive from the clients, opening a socket to the server for each new one.
fn from_clients(shared: &Arc<Shared>, front: &Arc<UdpSocket>, server: SocketAddr, seed: u64) {
    let mut flows: HashMap<SocketAddr, (Arc<UdpSocket>, Lane)> = HashMap::new();
    let mut replies: Vec<JoinHandle<()>> = Vec::new();
    let mut buf = vec![0u8; 65536];
    while !shared.stopped() {
        // A timeout, or an ICMP error reported for an earlier send: look again.
        let Ok((n, client)) = front.recv_from(&mut buf) else { continue };
        if !flows.contains_key(&client) {
            let number = flows.len() as u64 * 2;
            let up = UdpSocket::bind("127.0.0.1:0").and_then(|up| {
                up.connect(server)?;
                up.set_read_timeout(Some(POLL))?;
                Ok(Arc::new(up))
            });
            let up = match up {
                Ok(up) => up,
                Err(e) => {
                    eprintln!("netem: no socket for {client}: {e}");
                    continue;
                }
            };
            flows.insert(client, (up.clone(), Lane::new(seed, number)));
            let (shared, front) = (shared.clone(), front.clone());
            replies.push(thread::spawn(move || {
                let mut lane = Lane::new(seed, number + 1);
                let mut buf = vec![0u8; 65536];
                while !shared.stopped() {
                    if let Ok(n) = up.recv(&mut buf) {
                        shared.accept(&mut lane, &front, Some(client), &buf[..n]);
                    }
                }
            }));
        }
        if let Some((up, lane)) = flows.get_mut(&client) {
            shared.accept(lane, up, None, &buf[..n]);
        }
    }
    for t in replies {
        let _ = t.join();
    }
}
