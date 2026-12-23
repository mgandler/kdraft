//! Background worker threads with "latest wins" slots: submitting a job
//! for a slot that already has a pending job replaces it. Results come
//! back through a channel the UI drains each frame; a waker (the GUI's
//! repaint request) is called after each result.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

type Waker = Arc<dyn Fn() + Send + Sync>;

/// The flag a running job is given: set when the job's slot is no
/// longer wanted. A job that can stop early looks at it; one that
/// cannot simply finishes and its result is dropped.
pub type Cancel = Arc<AtomicBool>;

struct Queue<J> {
    jobs: VecDeque<(String, J)>,
    /// Jobs picked up and not yet finished, with their cancel flags.
    running: Vec<(String, Cancel)>,
    closed: bool,
}

struct Shared<J> {
    q: Mutex<Queue<J>>,
    cv: Condvar,
}

pub struct Worker<J: Send + 'static, R: Send + 'static> {
    shared: Arc<Shared<J>>,
    rx: Receiver<(String, R)>,
    threads: Vec<JoinHandle<()>>,
}

impl<J: Send + 'static, R: Send + 'static> Worker<J, R> {
    /// Starts `threads` threads running `f` on submitted jobs.
    pub fn new(
        name: &str,
        threads: usize,
        f: impl Fn(J, &Cancel) -> R + Send + Sync + 'static,
        waker: Waker,
    ) -> Worker<J, R> {
        let shared = Arc::new(Shared {
            q: Mutex::new(Queue {
                jobs: VecDeque::new(),
                running: Vec::new(),
                closed: false,
            }),
            cv: Condvar::new(),
        });
        let (tx, rx) = channel::<(String, R)>();
        let f = Arc::new(f);
        let mut handles = Vec::new();
        for i in 0..threads.max(1) {
            let shared = Arc::clone(&shared);
            let tx: Sender<(String, R)> = tx.clone();
            let f = Arc::clone(&f);
            let waker = Arc::clone(&waker);
            let spawned = std::thread::Builder::new()
                .name(format!("{name}-{i}"))
                .spawn(move || loop {
                    let (job, cancel) = {
                        // A poisoned lock means a job panicked; the queue
                        // itself is still consistent.
                        let mut q = shared.q.lock().unwrap_or_else(|e| e.into_inner());
                        loop {
                            if q.closed {
                                return;
                            }
                            if let Some(j) = q.jobs.pop_front() {
                                let c: Cancel = Arc::new(AtomicBool::new(false));
                                q.running.push((j.0.clone(), Arc::clone(&c)));
                                break (j, c);
                            }
                            q = shared.cv.wait(q).unwrap_or_else(|e| e.into_inner());
                        }
                    };
                    let (slot, j) = job;
                    let r = f(j, &cancel);
                    {
                        let mut q = shared.q.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(i) = q.running.iter().position(|(_, c)| Arc::ptr_eq(c, &cancel))
                        {
                            q.running.remove(i);
                        }
                    }
                    if tx.send((slot, r)).is_err() {
                        return;
                    }
                    waker();
                });
            if let Ok(h) = spawned {
                handles.push(h);
            }
        }
        Worker {
            shared,
            rx,
            threads: handles,
        }
    }

    /// Queues `job` for `slot`, replacing a pending job of the same
    /// slot. A job of that slot that is already running is left alone:
    /// its result is still worth showing until the newer one is there
    /// (see [`Worker::supersede`] for the jobs where it is not).
    pub fn submit(&self, slot: &str, job: J) {
        let mut q = self.shared.q.lock().unwrap_or_else(|e| e.into_inner());
        q.jobs.retain(|(s, _)| s != slot);
        q.jobs.push_back((slot.to_string(), job));
        drop(q);
        self.shared.cv.notify_one();
    }

    /// Sets the cancel flag of the running job of `slot`. Only for work
    /// that is long, can stop early and is known to be out of date (a
    /// section cut whose plane has moved): cancelling throws the result
    /// away, so doing it on every request would leave a slot whose job
    /// takes longer than a frame without a picture for ever.
    pub fn supersede(&self, slot: &str) {
        let q = self.shared.q.lock().unwrap_or_else(|e| e.into_inner());
        for (s, c) in &q.running {
            if s == slot {
                c.store(true, Ordering::Relaxed);
            }
        }
    }

    /// Whether a job for `slot` is waiting (not yet started).
    pub fn is_pending(&self, slot: &str) -> bool {
        let q = self.shared.q.lock().unwrap_or_else(|e| e.into_inner());
        q.jobs.iter().any(|(s, _)| s == slot)
    }

    /// Whether a job for `slot` has been picked up and not finished
    /// (and has not been cancelled).
    pub fn is_running(&self, slot: &str) -> bool {
        let q = self.shared.q.lock().unwrap_or_else(|e| e.into_inner());
        q.running
            .iter()
            .any(|(s, c)| s == slot && !c.load(Ordering::Relaxed))
    }

    /// Jobs waiting plus running; a running job whose flag is set is
    /// not counted, so the status line stops showing work nobody wants.
    pub fn busy(&self) -> usize {
        let q = self.shared.q.lock().unwrap_or_else(|e| e.into_inner());
        q.jobs.len()
            + q.running
                .iter()
                .filter(|(_, c)| !c.load(Ordering::Relaxed))
                .count()
    }

    /// Drops the waiting jobs whose slot `gone` says is no longer
    /// wanted, and sets the cancel flag of the running ones; returns how
    /// many were dropped or flagged.
    pub fn cancel_where(&self, gone: impl Fn(&str) -> bool) -> usize {
        let mut q = self.shared.q.lock().unwrap_or_else(|e| e.into_inner());
        let n = q.jobs.len();
        q.jobs.retain(|(s, _)| !gone(s));
        let dropped = n - q.jobs.len();
        let mut flagged = 0;
        for (s, c) in &q.running {
            if gone(s) && !c.swap(true, Ordering::Relaxed) {
                flagged += 1;
            }
        }
        dropped + flagged
    }

    /// Drops all waiting jobs.
    pub fn clear(&self) {
        let mut q = self.shared.q.lock().unwrap_or_else(|e| e.into_inner());
        q.jobs.clear();
    }

    /// Finished results so far.
    pub fn results(&self) -> Vec<(String, R)> {
        self.rx.try_iter().collect()
    }

    /// Whether worker threads could be started (false if the OS refused).
    pub fn has_threads(&self) -> bool {
        !self.threads.is_empty()
    }
}

impl<J: Send + 'static, R: Send + 'static> Drop for Worker<J, R> {
    fn drop(&mut self) {
        {
            let mut q = self.shared.q.lock().unwrap_or_else(|e| e.into_inner());
            q.closed = true;
            q.jobs.clear();
            // Running jobs that can stop early do.
            for (_, c) in &q.running {
                c.store(true, Ordering::Relaxed);
            }
        }
        self.shared.cv.notify_all();
        // Running jobs finish on their own; the threads are not joined so
        // a long kicad-cli run never blocks closing the window.
        self.threads.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    fn wait_for<R: Send + 'static, J: Send + 'static>(
        w: &Worker<J, R>,
        n: usize,
    ) -> Vec<(String, R)> {
        let t = Instant::now();
        let mut out = Vec::new();
        while out.len() < n && t.elapsed() < Duration::from_secs(10) {
            out.extend(w.results());
            std::thread::sleep(Duration::from_millis(2));
        }
        out
    }

    #[test]
    fn runs_jobs_and_wakes() {
        let wakes = Arc::new(AtomicUsize::new(0));
        let w2 = Arc::clone(&wakes);
        let w = Worker::new(
            "t",
            2,
            |x: u32, _c: &Cancel| x * 2,
            Arc::new(move || {
                w2.fetch_add(1, Ordering::SeqCst);
            }),
        );
        assert!(w.has_threads());
        for i in 0..5 {
            w.submit(&format!("s{i}"), i);
        }
        let mut r = wait_for(&w, 5);
        r.sort();
        assert_eq!(
            r.iter().map(|x| x.1).collect::<Vec<_>>(),
            vec![0, 2, 4, 6, 8]
        );
        assert_eq!(wakes.load(Ordering::SeqCst), 5);
        assert_eq!(w.busy(), 0);
    }

    #[test]
    fn cancel_drops_matching_waiting_jobs() {
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let g = Arc::clone(&gate);
        let w = Worker::new(
            "t",
            1,
            move |x: u32, _c: &Cancel| {
                let (m, cv) = &*g;
                let mut open = m.lock().unwrap();
                while !*open {
                    open = cv.wait(open).unwrap();
                }
                x
            },
            Arc::new(|| {}),
        );
        w.submit("busy", 0);
        let t = Instant::now();
        while w.is_pending("busy") && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(1));
        }
        w.submit("thumb:a", 1);
        w.submit("sheet:a", 2);
        w.submit("thumb:b", 3);
        assert_eq!(w.cancel_where(|s| s.ends_with(":a")), 2);
        {
            let (m, cv) = &*gate;
            *m.lock().unwrap() = true;
            cv.notify_all();
        }
        let r = wait_for(&w, 2);
        assert_eq!(r, vec![("busy".to_string(), 0), ("thumb:b".to_string(), 3)]);
    }

    #[test]
    fn latest_job_per_slot_wins() {
        // One thread blocked on a gate, so later submissions queue up.
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let g = Arc::clone(&gate);
        let w = Worker::new(
            "t",
            1,
            move |x: u32, _c: &Cancel| {
                let (m, cv) = &*g;
                let mut open = m.lock().unwrap();
                while !*open {
                    open = cv.wait(open).unwrap();
                }
                x
            },
            Arc::new(|| {}),
        );
        w.submit("first", 0);
        // Wait until "first" runs.
        let t = Instant::now();
        while w.is_pending("first") && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(1));
        }
        for v in 1..=5 {
            w.submit("slot", v);
        }
        assert!(w.is_pending("slot"));
        assert_eq!(w.busy(), 2);
        {
            let (m, cv) = &*gate;
            *m.lock().unwrap() = true;
            cv.notify_all();
        }
        let r = wait_for(&w, 2);
        assert_eq!(r, vec![("first".to_string(), 0), ("slot".to_string(), 5)]);
    }

    /// A job that has already started can be cancelled: its flag is set,
    /// it is no longer counted as busy, and the job itself sees it.
    #[test]
    fn a_running_job_can_be_cancelled() {
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let seen = Arc::new(AtomicBool::new(false));
        let (g, sn) = (Arc::clone(&gate), Arc::clone(&seen));
        let w = Worker::new(
            "t",
            1,
            move |x: u32, c: &Cancel| {
                let (m, cv) = &*g;
                let mut open = m.lock().unwrap();
                while !*open {
                    open = cv.wait(open).unwrap();
                }
                // What a long job does: look at the flag as it goes.
                if c.load(Ordering::Relaxed) {
                    sn.store(true, Ordering::Relaxed);
                }
                x
            },
            Arc::new(|| {}),
        );
        w.submit("item:a", 7);
        let t = Instant::now();
        while w.is_pending("item:a") && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(1));
        }
        // Running, and counted.
        assert_eq!(w.busy(), 1);
        assert_eq!(w.cancel_where(|s| s == "item:a"), 1);
        // Flagged: not work anybody is waiting for any more.
        assert_eq!(w.busy(), 0);
        // Cancelling twice counts once.
        assert_eq!(w.cancel_where(|s| s == "item:a"), 0);
        {
            let (m, cv) = &*gate;
            *m.lock().unwrap() = true;
            cv.notify_all();
        }
        let r = wait_for(&w, 1);
        assert_eq!(r, vec![("item:a".to_string(), 7)]);
        assert!(seen.load(Ordering::Relaxed), "the job never saw the flag");
        // The slot is clear again.
        assert_eq!(w.busy(), 0);
    }

    /// A newer job for the same slot leaves the one running alone,
    /// unless it is superseded on purpose.
    #[test]
    fn only_superseding_cancels_the_job_running() {
        for supersede in [false, true] {
            newer_job(supersede);
        }
    }

    fn newer_job(supersede: bool) {
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let g = Arc::clone(&gate);
        let w = Worker::new(
            "t",
            1,
            move |x: u32, c: &Cancel| {
                let (m, cv) = &*g;
                let mut open = m.lock().unwrap();
                while !*open {
                    open = cv.wait(open).unwrap();
                }
                // A job that can stop early says so with 0.
                if c.load(Ordering::Relaxed) {
                    0
                } else {
                    x
                }
            },
            Arc::new(|| {}),
        );
        w.submit("item:v", 1);
        let t = Instant::now();
        while w.is_pending("item:v") && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(1));
        }
        if supersede {
            w.supersede("item:v");
        }
        w.submit("item:v", 2);
        {
            let (m, cv) = &*gate;
            *m.lock().unwrap() = true;
            cv.notify_all();
        }
        let r = wait_for(&w, 2);
        assert_eq!(
            r,
            vec![
                ("item:v".to_string(), if supersede { 0 } else { 1 }),
                ("item:v".to_string(), 2)
            ],
            "supersede: {supersede}"
        );
    }
}
