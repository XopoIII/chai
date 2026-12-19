//! Bounded worker pool for DNS packets forwarded to the upstream resolver.
//!
//! The relay loop never waits on an upstream socket. It hands misses to this
//! pool and keeps answering local names and cached answers; finished replies
//! come back over a bounded channel.

use std::net::{SocketAddr, UdpSocket};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::Duration;

/// Workers that may wait on an upstream socket at once.
const WORKERS: usize = 8;
/// Queued misses before the relay drops new ones instead of growing memory.
const QUEUE_CAPACITY: usize = 32;
/// Finished answers waiting for the relay loop to send them.
const REPLY_CAPACITY: usize = 64;
/// How long one forwarded query waits for its upstream answer.
const UPSTREAM_TIMEOUT: Duration = Duration::from_secs(2);

/// One query the relay loop wants forwarded upstream.
#[derive(Debug)]
pub(super) struct Job {
    pub(super) packet: Vec<u8>,
    pub(super) peer: SocketAddr,
    pub(super) key: (String, u16),
}

/// A forwarded query with its upstream answer, when one arrived.
#[derive(Debug)]
pub(super) struct Reply {
    pub(super) peer: SocketAddr,
    pub(super) key: (String, u16),
    pub(super) response: Option<Vec<u8>>,
}

/// The relay's handle to the forwarding pool.
#[derive(Debug)]
pub(super) struct Forwarder {
    jobs: SyncSender<Job>,
    replies: Receiver<Reply>,
}

impl Forwarder {
    /// Starts the fixed worker set sharing the current upstream address.
    pub(super) fn start(upstream: Arc<RwLock<Option<SocketAddr>>>) -> Self {
        let (jobs_tx, jobs_rx) = sync_channel::<Job>(QUEUE_CAPACITY);
        let (replies_tx, replies_rx) = sync_channel::<Reply>(REPLY_CAPACITY);
        let shared = Arc::new(Mutex::new(jobs_rx));
        for index in 0..WORKERS {
            let jobs = Arc::clone(&shared);
            let replies = replies_tx.clone();
            let address = Arc::clone(&upstream);
            let _ = thread::Builder::new()
                .name(format!("dns-forward-{index}"))
                .spawn(move || worker(&jobs, &replies, &address));
        }
        drop(replies_tx);
        Forwarder {
            jobs: jobs_tx,
            replies: replies_rx,
        }
    }

    /// Queues a miss; returns false when the queue is full or the pool gone.
    pub(super) fn try_submit(&self, job: Job) -> bool {
        match self.jobs.try_send(job) {
            Ok(()) => true,
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => false,
        }
    }

    /// Returns the next finished answer without waiting.
    pub(super) fn try_recv(&self) -> Option<Reply> {
        self.replies.try_recv().ok()
    }

    /// Waits no longer than `timeout` for the next finished answer.
    pub(super) fn wait(&self, timeout: Duration) -> Option<Reply> {
        self.replies.recv_timeout(timeout).ok()
    }
}

fn worker(
    jobs: &Mutex<Receiver<Job>>,
    replies: &SyncSender<Reply>,
    upstream: &RwLock<Option<SocketAddr>>,
) {
    loop {
        let job = {
            let guard = match jobs.lock() {
                Ok(guard) => guard,
                Err(poison) => poison.into_inner(),
            };
            guard.recv()
        };
        let Ok(job) = job else {
            break;
        };
        let address = upstream.read().map_or(None, |current| *current);
        let response = forward(address, &job.packet);
        let reply = Reply {
            peer: job.peer,
            key: job.key,
            response,
        };
        if replies.send(reply).is_err() {
            break;
        }
    }
}

/// Sends one packet to the upstream resolver and waits for its answer.
fn forward(upstream: Option<SocketAddr>, packet: &[u8]) -> Option<Vec<u8>> {
    let upstream = upstream?;
    let socket = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    socket.set_read_timeout(Some(UPSTREAM_TIMEOUT)).ok()?;
    socket.connect(upstream).ok()?;
    socket.send(packet).ok()?;
    let mut buffer = [0u8; 4096];
    let length = socket.recv(&mut buffer).ok()?;
    Some(buffer[..length].to_vec())
}
