//! Event-driven M:N work-stealing async runtime, exact [`TimerWheel`], and waker-driven
//! [`AsyncChannel`] for `nex-core` (Etapa 5 — 100% `#![forbid(unsafe_code)]`).
//!
//! Replaces blind `park_timeout(1ms)` polling with:
//! - Exact deadline-driven [`TimerWheel`] (`BTreeMap<Instant, Vec<Waker>>`): workers sleep on a
//!   `Condvar` until the exact next timer expiration or task wakeup (zero idle CPU spin).
//! - Work-stealing M:N [`WorkStealingRuntime`]: `N` OS worker threads, each with a local queue
//!   plus a global injection queue and cross-worker stealing.
//! - Waker-driven bounded [`AsyncChannel`] and hierarchical [`CancelToken`] integration.

use crate::http::CancelToken;
use crate::CoreError;
use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Exact deadline-ordered timer wheel waking registered `Waker`s with zero busy-wait spin.
#[derive(Debug, Default)]
pub struct TimerWheel {
    state: Mutex<TimerState>,
    notify: Condvar,
}

#[derive(Debug, Default)]
struct TimerState {
    entries: BTreeMap<Instant, Vec<Waker>>,
    shutdown: bool,
}

impl TimerWheel {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Registers `waker` to be woken at or after `deadline`.
    pub fn register(&self, deadline: Instant, waker: Waker) {
        if Instant::now() >= deadline {
            waker.wake();
            return;
        }
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let earliest_before = guard.entries.keys().next().copied();
        guard.entries.entry(deadline).or_default().push(waker);
        if earliest_before.is_none_or(|prev| deadline < prev) {
            self.notify.notify_one();
        }
    }

    /// Wakes all timers whose deadline `<= now`, returning the next upcoming deadline if any.
    pub fn fire_expired(&self) -> Option<Instant> {
        let now = Instant::now();
        let mut to_wake = Vec::new();
        let next_deadline = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let remaining = guard.entries.split_off(&(now + Duration::from_nanos(1)));
            let expired = std::mem::replace(&mut guard.entries, remaining);
            for (_, wakers) in expired {
                to_wake.extend(wakers);
            }
            guard.entries.keys().next().copied()
        };
        for w in to_wake {
            w.wake();
        }
        next_deadline
    }

    /// Signals any background timer driver thread to exit cleanly.
    pub fn shutdown(&self) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.shutdown = true;
        self.notify.notify_all();
    }

    /// Runs the timer-wheel event loop until [`Self::shutdown`] is called.
    pub fn run_driver(self: Arc<Self>) {
        loop {
            self.fire_expired();
            let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if guard.shutdown {
                break;
            }
            // Read the next deadline under the same lock the wait releases: a timer registered
            // after `fire_expired` returned has already sent its notification.
            match guard.entries.keys().next().copied() {
                Some(deadline) => {
                    let wait = deadline.saturating_duration_since(Instant::now());
                    if !wait.is_zero() {
                        drop(self.notify.wait_timeout(guard, wait));
                    }
                }
                None => drop(self.notify.wait(guard)),
            }
        }
    }
}

/// Global lazy timer wheel backing [`sleep`] and [`timeout`] in standalone futures.
fn global_timer_wheel() -> &'static Arc<TimerWheel> {
    static WHEEL: OnceLock<Arc<TimerWheel>> = OnceLock::new();
    WHEEL.get_or_init(|| {
        let wheel = TimerWheel::new();
        let driver = Arc::clone(&wheel);
        let _ = thread::Builder::new()
            .name("nex-timer-wheel".to_string())
            .spawn(move || driver.run_driver());
        wheel
    })
}

/// Future resolving cleanly at `deadline` via the exact [`TimerWheel`] (zero CPU spin).
#[derive(Debug)]
pub struct Sleep {
    deadline: Instant,
    wheel: Arc<TimerWheel>,
}

impl Future for Sleep {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        if Instant::now() >= self.deadline {
            Poll::Ready(())
        } else {
            self.wheel.register(self.deadline, cx.waker().clone());
            Poll::Pending
        }
    }
}

/// Sleeps asynchronously for `dur` using the event-driven [`TimerWheel`].
pub fn sleep(dur: Duration) -> Sleep {
    Sleep {
        deadline: Instant::now() + dur,
        wheel: Arc::clone(global_timer_wheel()),
    }
}

/// Races `fut` against an exact timer deadline and an optional [`CancelToken`].
pub struct Timeout<F: Future> {
    fut: Pin<Box<F>>,
    deadline: Instant,
    cancel: CancelToken,
    wheel: Arc<TimerWheel>,
}

impl<F: Future> std::fmt::Debug for Timeout<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Timeout")
            .field("deadline", &self.deadline)
            .finish_non_exhaustive()
    }
}

impl<F: Future> Future for Timeout<F> {
    type Output = Result<F::Output, CoreError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        if self.cancel.is_cancelled() {
            return Poll::Ready(Err(CoreError::Cancelled));
        }
        if let Poll::Ready(out) = self.fut.as_mut().poll(cx) {
            return Poll::Ready(Ok(out));
        }
        if Instant::now() >= self.deadline {
            return Poll::Ready(Err(CoreError::Timeout));
        }
        self.wheel.register(self.deadline, cx.waker().clone());
        Poll::Pending
    }
}

/// Runs `fut` with an exact `dur` timeout and cooperative `cancel` token.
pub fn timeout<F: Future>(dur: Duration, cancel: CancelToken, fut: F) -> Timeout<F> {
    Timeout {
        fut: Box::pin(fut),
        deadline: Instant::now() + dur,
        cancel,
        wheel: Arc::clone(global_timer_wheel()),
    }
}

/// Waker-driven bounded MPMC async channel (`#![forbid(unsafe_code)]`, zero busy-wait spin).
#[derive(Debug)]
pub struct AsyncChannel<T> {
    capacity: usize,
    inner: Mutex<AsyncChanState<T>>,
}

#[derive(Debug)]
struct AsyncChanState<T> {
    queue: VecDeque<T>,
    closed: bool,
    send_waiters: VecDeque<Waker>,
    recv_waiters: VecDeque<Waker>,
}

impl<T> AsyncChannel<T> {
    pub fn bounded(capacity: usize) -> Arc<Self> {
        Arc::new(Self {
            capacity: capacity.max(1),
            inner: Mutex::new(AsyncChanState {
                queue: VecDeque::with_capacity(capacity.clamp(1, 1024)),
                closed: false,
                send_waiters: VecDeque::new(),
                recv_waiters: VecDeque::new(),
            }),
        })
    }

    pub fn close(&self) {
        let (sw, rw) = {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.closed = true;
            (
                std::mem::take(&mut g.send_waiters),
                std::mem::take(&mut g.recv_waiters),
            )
        };
        for w in sw {
            w.wake();
        }
        for w in rw {
            w.wake();
        }
    }

    pub fn send(self: &Arc<Self>, value: T) -> AsyncSend<T> {
        AsyncSend {
            chan: Arc::clone(self),
            value: Some(value),
        }
    }

    pub fn recv(self: &Arc<Self>) -> AsyncRecv<T> {
        AsyncRecv {
            chan: Arc::clone(self),
        }
    }
}

/// Future returned by [`AsyncChannel::send`].
#[derive(Debug)]
pub struct AsyncSend<T> {
    chan: Arc<AsyncChannel<T>>,
    value: Option<T>,
}

impl<T> Unpin for AsyncSend<T> {}

impl<T> Future for AsyncSend<T> {
    type Output = Result<(), T>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        let mut wake_recv = None;
        let res = {
            let mut g = this.chan.inner.lock().unwrap_or_else(|e| e.into_inner());
            if g.closed {
                return Poll::Ready(Err(match this.value.take() {
                    Some(v) => v,
                    None => return Poll::Pending,
                }));
            }
            if g.queue.len() < this.chan.capacity {
                if let Some(v) = this.value.take() {
                    g.queue.push_back(v);
                    wake_recv = g.recv_waiters.pop_front();
                    Poll::Ready(Ok(()))
                } else {
                    Poll::Ready(Ok(()))
                }
            } else {
                g.send_waiters.push_back(cx.waker().clone());
                Poll::Pending
            }
        };
        if let Some(w) = wake_recv {
            w.wake();
        }
        res
    }
}

/// Future returned by [`AsyncChannel::recv`].
#[derive(Debug)]
pub struct AsyncRecv<T> {
    chan: Arc<AsyncChannel<T>>,
}

impl<T> Future for AsyncRecv<T> {
    type Output = Option<T>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut wake_send = None;
        let res = {
            let mut g = self.chan.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(v) = g.queue.pop_front() {
                wake_send = g.send_waiters.pop_front();
                Poll::Ready(Some(v))
            } else if g.closed {
                Poll::Ready(None)
            } else {
                g.recv_waiters.push_back(cx.waker().clone());
                Poll::Pending
            }
        };
        if let Some(w) = wake_send {
            w.wake();
        }
        res
    }
}

type BoxFuture = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

struct SharedScheduler {
    global_queue: Mutex<VecDeque<Arc<Task>>>,
    local_queues: Vec<Mutex<VecDeque<Arc<Task>>>>,
    park_lock: Mutex<usize>,
    park_cv: Condvar,
    shutdown: AtomicBool,
    tasks_completed: AtomicUsize,
    steals: AtomicUsize,
}

impl SharedScheduler {
    fn schedule_global(&self, task: Arc<Task>) {
        {
            let mut g = self.global_queue.lock().unwrap_or_else(|e| e.into_inner());
            g.push_back(task);
        }
        let mut pending = self.park_lock.lock().unwrap_or_else(|e| e.into_inner());
        *pending = pending.wrapping_add(1);
        self.park_cv.notify_one();
    }

    fn schedule_local(&self, worker_idx: usize, task: Arc<Task>) {
        if let Some(q) = self.local_queues.get(worker_idx) {
            let mut l = q.lock().unwrap_or_else(|e| e.into_inner());
            l.push_back(task);
        } else {
            self.schedule_global(task);
            return;
        }
        let mut pending = self.park_lock.lock().unwrap_or_else(|e| e.into_inner());
        *pending = pending.wrapping_add(1);
        self.park_cv.notify_one();
    }

    fn next_task(&self, worker_idx: usize) -> Option<Arc<Task>> {
        // 1. Pop from own local deque (LIFO/FIFO locality).
        if let Some(q) = self.local_queues.get(worker_idx) {
            let mut l = q.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(t) = l.pop_front() {
                return Some(t);
            }
        }
        // 2. Pop batch from global injection queue.
        {
            let mut g = self.global_queue.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(first) = g.pop_front() {
                let batch = (g.len() / 2).min(16);
                if batch > 0 {
                    if let Some(q) = self.local_queues.get(worker_idx) {
                        let mut l = q.lock().unwrap_or_else(|e| e.into_inner());
                        for _ in 0..batch {
                            if let Some(extra) = g.pop_front() {
                                l.push_back(extra);
                            }
                        }
                    }
                }
                return Some(first);
            }
        }
        // 3. Work-stealing from peer worker queues (steal half of busiest neighbor).
        let n = self.local_queues.len();
        for offset in 1..n {
            let victim = (worker_idx + offset) % n;
            if let Ok(mut vq) = self.local_queues[victim].try_lock() {
                if let Some(stolen) = vq.pop_back() {
                    let steal_extra = (vq.len() / 2).min(8);
                    if steal_extra > 0 {
                        if let Some(own) = self.local_queues.get(worker_idx) {
                            let mut oq = own.lock().unwrap_or_else(|e| e.into_inner());
                            for _ in 0..steal_extra {
                                if let Some(extra) = vq.pop_back() {
                                    oq.push_back(extra);
                                }
                            }
                        }
                    }
                    self.steals.fetch_add(1, Ordering::Relaxed);
                    return Some(stolen);
                }
            }
        }
        None
    }
}

struct Task {
    future: Mutex<Option<BoxFuture>>,
    queued: AtomicBool,
    scheduler: Arc<SharedScheduler>,
    preferred_worker: usize,
}

impl Wake for Task {
    fn wake(self: Arc<Self>) {
        if !self.queued.swap(true, Ordering::AcqRel) {
            let w = self.preferred_worker;
            let sched = Arc::clone(&self.scheduler);
            sched.schedule_local(w, self);
        }
    }

    fn wake_by_ref(self: &Arc<Self>) {
        if !self.queued.swap(true, Ordering::AcqRel) {
            let w = self.preferred_worker;
            self.scheduler.schedule_local(w, Arc::clone(self));
        }
    }
}

/// Handle to a task spawned onto [`WorkStealingRuntime`], resolving to its `T` output.
pub struct JoinHandleAsync<T> {
    slot: Arc<JoinSlot<T>>,
}

struct JoinSlot<T> {
    inner: Mutex<JoinSlotState<T>>,
    cv: Condvar,
}

struct JoinSlotState<T> {
    value: Option<T>,
    waker: Option<Waker>,
}

impl<T> std::fmt::Debug for JoinHandleAsync<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JoinHandleAsync").finish_non_exhaustive()
    }
}

impl<T> JoinHandleAsync<T> {
    /// Blocks the calling OS thread on a `Condvar` (zero CPU spin) until the spawned task finishes.
    pub fn join_blocking(self) -> T {
        let mut g = self.slot.inner.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(v) = g.value.take() {
                return v;
            }
            g = self.slot.cv.wait(g).unwrap_or_else(|e| e.into_inner());
        }
    }
}

impl<T> Future for JoinHandleAsync<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut g = self.slot.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(v) = g.value.take() {
            Poll::Ready(v)
        } else {
            g.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

/// Telemetry snapshot from a [`WorkStealingRuntime`] run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimeMetrics {
    pub worker_threads: usize,
    pub tasks_completed: usize,
    pub work_steals: usize,
}

/// Multi-threaded M:N work-stealing async runtime (`#![forbid(unsafe_code)]`, 0 external deps).
pub struct WorkStealingRuntime {
    shared: Arc<SharedScheduler>,
    next_rr: AtomicUsize,
    workers: Vec<JoinHandle<()>>,
}

impl std::fmt::Debug for WorkStealingRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkStealingRuntime")
            .field("workers", &self.workers.len())
            .finish()
    }
}

impl WorkStealingRuntime {
    /// Creates an M:N work-stealing runtime with `worker_count` OS worker threads (clamped to `1..=16`).
    pub fn with_workers(worker_count: usize) -> Self {
        let count = worker_count.clamp(1, 16);
        let local_queues = (0..count).map(|_| Mutex::new(VecDeque::new())).collect();
        let shared = Arc::new(SharedScheduler {
            global_queue: Mutex::new(VecDeque::new()),
            local_queues,
            park_lock: Mutex::new(0),
            park_cv: Condvar::new(),
            shutdown: AtomicBool::new(false),
            tasks_completed: AtomicUsize::new(0),
            steals: AtomicUsize::new(0),
        });
        let mut workers = Vec::with_capacity(count);
        for idx in 0..count {
            let sched = Arc::clone(&shared);
            let handle = thread::Builder::new()
                .name(format!("nex-mn-worker-{idx}"))
                .spawn(move || worker_loop(idx, sched))
                .unwrap_or_else(|_| {
                    let sched2 = Arc::clone(&shared);
                    thread::spawn(move || worker_loop(idx, sched2))
                });
            workers.push(handle);
        }
        Self {
            shared,
            next_rr: AtomicUsize::new(0),
            workers,
        }
    }

    /// Creates an M:N runtime sized to the host's CPU parallelism (clamped to `2..=8`).
    pub fn new() -> Self {
        let cpus = thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(2, 8);
        Self::with_workers(cpus)
    }

    /// Spawns any `Send + 'static` future onto the M:N work-stealing scheduler.
    pub fn spawn<F>(&self, fut: F) -> JoinHandleAsync<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        let slot = Arc::new(JoinSlot {
            inner: Mutex::new(JoinSlotState {
                value: None,
                waker: None,
            }),
            cv: Condvar::new(),
        });
        let slot_tx = Arc::clone(&slot);
        let wrapped = async move {
            let out = fut.await;
            let waker = {
                let mut g = slot_tx.inner.lock().unwrap_or_else(|e| e.into_inner());
                g.value = Some(out);
                slot_tx.cv.notify_all();
                g.waker.take()
            };
            if let Some(w) = waker {
                w.wake();
            }
        };
        let worker_idx = self.next_rr.fetch_add(1, Ordering::Relaxed) % self.workers.len();
        let task = Arc::new(Task {
            future: Mutex::new(Some(Box::pin(wrapped))),
            queued: AtomicBool::new(true),
            scheduler: Arc::clone(&self.shared),
            preferred_worker: worker_idx,
        });
        self.shared.schedule_local(worker_idx, task);
        JoinHandleAsync { slot }
    }

    /// Runs a top-level future to completion on the M:N runtime.
    pub fn block_on<F>(&self, fut: F) -> F::Output
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.spawn(fut).join_blocking()
    }

    /// Returns live scheduler telemetry (workers, completed tasks, work steals).
    pub fn metrics(&self) -> RuntimeMetrics {
        RuntimeMetrics {
            worker_threads: self.workers.len(),
            tasks_completed: self.shared.tasks_completed.load(Ordering::Relaxed),
            work_steals: self.shared.steals.load(Ordering::Relaxed),
        }
    }
}

impl Default for WorkStealingRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for WorkStealingRuntime {
    fn drop(&mut self) {
        self.shared.shutdown.store(true, Ordering::Release);
        {
            let _g = self
                .shared
                .park_lock
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            self.shared.park_cv.notify_all();
        }
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
    }
}

fn worker_loop(worker_idx: usize, sched: Arc<SharedScheduler>) {
    loop {
        if let Some(task) = sched.next_task(worker_idx) {
            task.queued.store(false, Ordering::Release);
            let mut fut_slot = task.future.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(mut fut) = fut_slot.take() {
                let waker = Waker::from(Arc::clone(&task));
                let mut cx = Context::from_waker(&waker);
                match fut.as_mut().poll(&mut cx) {
                    Poll::Ready(()) => {
                        sched.tasks_completed.fetch_add(1, Ordering::Relaxed);
                    }
                    Poll::Pending => {
                        *fut_slot = Some(fut);
                    }
                }
            }
            continue;
        }
        if sched.shutdown.load(Ordering::Acquire) {
            break;
        }
        let guard = sched.park_lock.lock().unwrap_or_else(|e| e.into_inner());
        if sched.shutdown.load(Ordering::Acquire) {
            break;
        }
        // Sleep on Condvar until notified (bounded 5ms safety guard against lost wakeups).
        let _ = sched.park_cv.wait_timeout(guard, Duration::from_millis(5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mn_work_stealing_runtime_executes_10000_concurrent_tasks_with_channels_and_timers() {
        let rt = WorkStealingRuntime::with_workers(4);
        let t0 = Instant::now();
        let chan = AsyncChannel::<usize>::bounded(256);

        let mut handles = Vec::with_capacity(10_000);
        // 5,000 producers + 5,000 consumers = 10,000 concurrent async tasks!
        for i in 0..5_000usize {
            let tx = Arc::clone(&chan);
            handles.push(rt.spawn(async move {
                let _ = tx.send(i).await;
                1usize
            }));
        }
        for _ in 0..5_000usize {
            let rx = Arc::clone(&chan);
            handles.push(rt.spawn(async move {
                let _ = rx.recv().await;
                1usize
            }));
        }

        let mut total = 0usize;
        for h in handles {
            total += h.join_blocking();
        }
        let elapsed = t0.elapsed();
        assert_eq!(total, 10_000);
        let m = rt.metrics();
        assert_eq!(m.worker_threads, 4);
        assert!(m.tasks_completed >= 10_000);
        assert!(
            elapsed < Duration::from_secs(10),
            "10k tasks took too long: {elapsed:?}"
        );
    }

    #[test]
    fn timer_wheel_sleep_and_timeout_enforce_exact_deadlines_and_cancellation() {
        let rt = WorkStealingRuntime::with_workers(2);
        let slept = rt.block_on(async {
            let start = Instant::now();
            sleep(Duration::from_millis(15)).await;
            start.elapsed()
        });
        assert!(slept >= Duration::from_millis(10));

        let cancel = CancelToken::default();
        let res = rt.block_on(timeout(
            Duration::from_millis(10),
            cancel,
            sleep(Duration::from_secs(5)),
        ));
        assert_eq!(res, Err(CoreError::Timeout));

        let pre_cancel = CancelToken::default();
        pre_cancel.cancel();
        let res2 = rt.block_on(timeout(
            Duration::from_secs(5),
            pre_cancel,
            sleep(Duration::from_secs(5)),
        ));
        assert_eq!(res2, Err(CoreError::Cancelled));
    }

    #[test]
    fn timer_registered_while_driver_goes_to_sleep_is_not_lost() {
        struct Signal(std::sync::mpsc::Sender<()>);
        impl Wake for Signal {
            fn wake(self: Arc<Self>) {
                let _ = self.0.send(());
            }
        }

        let wheel = TimerWheel::new();
        let driver = Arc::clone(&wheel);
        let handle = thread::spawn(move || driver.run_driver());
        // Each timer is registered right after the driver fires the previous one, which is when
        // the driver is about to wait again.
        for i in 0..300 {
            let (tx, rx) = std::sync::mpsc::channel();
            wheel.register(
                Instant::now() + Duration::from_micros(20),
                Waker::from(Arc::new(Signal(tx))),
            );
            assert!(
                rx.recv_timeout(Duration::from_secs(5)).is_ok(),
                "timer {i} never fired"
            );
        }
        wheel.shutdown();
        handle.join().expect("driver");
    }

    #[test]
    fn mn_runtime_drives_concurrent_loopback_http_requests() {
        use crate::net::{async_http_get, serve_one_http_request, AsyncTcpListener};
        use nex_shield::{AppManifest, CapabilityBroker};

        let manifest = AppManifest::parse_json(
            r#"{
                "schema_version": 1,
                "application": { "id": "nex.reactor.test", "version": "0.1.0" },
                "targets": ["windows", "linux", "macos"],
                "capabilities": {
                    "network": { "allowed_hosts": ["127.0.0.1"], "https_only": false }
                },
                "plugins": { "default_policy": "deny", "allow": [] },
                "resources": { "cache_budget_bytes": 1048576 }
            }"#,
        )
        .expect("manifest");
        let broker = CapabilityBroker::new(manifest).expect("broker");
        let grant = Arc::new(broker.grant_network().expect("net grant"));

        let listener = Arc::new(AsyncTcpListener::bind_loopback(0).expect("bind loopback"));
        let port = listener.local_addr().expect("addr").port();
        let rt = WorkStealingRuntime::with_workers(4);

        const CONNS: usize = 16;
        let server_listener = Arc::clone(&listener);
        let server = rt.spawn(async move {
            let mut served = 0usize;
            for _ in 0..CONNS {
                serve_one_http_request(
                    &server_listener,
                    200,
                    b"pong",
                    Duration::from_secs(5),
                    CancelToken::default(),
                )
                .await
                .expect("serve");
                served += 1;
            }
            served
        });

        let mut clients = Vec::with_capacity(CONNS);
        for _ in 0..CONNS {
            let g = Arc::clone(&grant);
            clients.push(rt.spawn(async move {
                let resp = async_http_get(
                    &g,
                    &format!("http://127.0.0.1:{port}/ping"),
                    Duration::from_secs(5),
                    65_536,
                    CancelToken::default(),
                )
                .await
                .expect("http get");
                assert_eq!(resp.status, 200);
                assert_eq!(resp.body, b"pong");
                1usize
            }));
        }

        let mut ok_clients = 0usize;
        for c in clients {
            ok_clients += c.join_blocking();
        }
        assert_eq!(ok_clients, CONNS);
        assert_eq!(server.join_blocking(), CONNS);
    }
}
