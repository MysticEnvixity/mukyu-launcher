#[cfg(not(feature = "std"))]
pub fn available() -> usize {
    1
}

#[cfg(not(feature = "std"))]
pub fn run(_threads: usize, job: &(dyn Fn(usize) + Sync)) {
    job(0)
}

#[cfg(feature = "std")]
pub use threaded::{available, run};

#[cfg(feature = "std")]
mod threaded {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};

    const MOST_THREADS: usize = 8;

    #[derive(Clone, Copy)]
    struct Job(*const (dyn Fn(usize) + Sync));
    unsafe impl Send for Job {}

    #[derive(Default)]
    struct State {
        job: Option<Job>,
        wanted: usize,
        running: usize,
        panicked: bool,
    }

    #[derive(Default)]
    struct Pool {
        owner: Mutex<()>,
        state: Mutex<State>,
        start: Condvar,
        done: Condvar,
    }

    impl Pool {
        fn state(&self) -> MutexGuard<'_, State> {
            self.state.lock().unwrap_or_else(|e| e.into_inner())
        }

        fn work(&self) {
            let mut state = self.state();
            loop {
                match state.job {
                    Some(job) if state.wanted > 0 => {
                        let index = state.wanted;
                        state.wanted -= 1;
                        state.running += 1;
                        drop(state);
                        let ok = catch_unwind(AssertUnwindSafe(|| unsafe { (*job.0)(index) })).is_ok();
                        state = self.state();
                        state.running -= 1;
                        state.panicked |= !ok;
                        if state.running == 0 {
                            self.done.notify_all();
                        }
                    }
                    _ => state = self.start.wait(state).unwrap_or_else(|e| e.into_inner()),
                }
            }
        }

        fn finish(&self) -> bool {
            let mut state = self.state();
            state.job = None;
            state.wanted = 0;
            while state.running > 0 {
                state = self.done.wait(state).unwrap_or_else(|e| e.into_inner());
            }
            core::mem::take(&mut state.panicked)
        }
    }

    pub fn available() -> usize {
        static COUNT: OnceLock<usize> = OnceLock::new();
        *COUNT.get_or_init(|| {
            std::thread::available_parallelism().map_or(1, |n| n.get()).min(MOST_THREADS)
        })
    }

    fn pool() -> &'static Pool {
        static POOL: OnceLock<&'static Pool> = OnceLock::new();
        POOL.get_or_init(|| {
            let pool: &'static Pool = std::boxed::Box::leak(Default::default());
            for _ in 1..available() {
                let _ = std::thread::Builder::new()
                    .name("slint-draw".into())
                    .stack_size(256 * 1024)
                    .spawn(move || pool.work());
            }
            pool
        })
    }

    pub fn run(threads: usize, job: &(dyn Fn(usize) + Sync)) {
        if threads <= 1 {
            return job(0);
        }
        let pool = pool();
        let Ok(_owner) = pool.owner.try_lock() else { return job(0) };
        struct Finish(&'static Pool);
        impl Drop for Finish {
            fn drop(&mut self) {
                if self.0.finish() && !std::thread::panicking() {
                    panic!("a drawing thread panicked");
                }
            }
        }
        {
            let mut state = pool.state();
            state.job = Some(Job(unsafe {
                core::mem::transmute::<
                    *const (dyn Fn(usize) + Sync + '_),
                    *const (dyn Fn(usize) + Sync + 'static),
                >(job)
            }));
            state.wanted = threads - 1;
        }
        pool.start.notify_all();
        let _finish = Finish(pool);
        job(0);
    }

    #[cfg(test)]
    mod tests {
        use std::sync::atomic::{AtomicUsize, Ordering};

        #[test]
        fn every_piece_of_work_is_done_exactly_once() {
            for round in 0..500 {
                let counts: std::vec::Vec<AtomicUsize> = (0..40).map(|_| AtomicUsize::new(0)).collect();
                let next = AtomicUsize::new(0);
                super::run(1 + round % super::available(), &|_| {
                    while let Some(c) = counts.get(next.fetch_add(1, Ordering::Relaxed)) {
                        c.fetch_add(1, Ordering::Relaxed);
                    }
                });
                assert!(counts.iter().all(|c| c.load(Ordering::Relaxed) == 1));
            }
        }
    }
}
