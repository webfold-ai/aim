pub struct Versioned<T> {
    current: Arc<Mutex<Arc<T>>>,
    // Orders writers so two concurrent `write()` calls can't both clone the same base and have
    // the second one clobber the first's mutation on publish — readers never take this lock.
    serialize: Arc<Mutex<()>>,
}

impl<T> Clone for Versioned<T> {
    fn clone(&self) -> Self {
        Versioned { current: Arc::clone(&self.current), serialize: Arc::clone(&self.serialize) }
    }
}

impl<T: Clone> Versioned<T> {
    pub fn new(value: T) -> Self {
        Versioned { current: Arc::new(Mutex::new(Arc::new(value))), serialize: Arc::new(Mutex::new(())) }
    }

    /// Pin the current snapshot: an `Arc` clone taken under the lock and released immediately —
    /// the ENTIRE lock-held window is O(1), never proportional to how much of `T` the caller then
    /// reads. Read every field of the returned `Arc<T>` afterward with no synchronization; it is a
    /// private, immutable view that no writer can ever mutate in place.
    pub async fn pin(&self) -> Arc<T> {
        Arc::clone(&*self.current.lock().await)
    }

    /// Publish a mutation as a new version. `mutate` runs against a private clone of the pinned
    /// snapshot with **no lock held** (the expensive part — cloning `T` and applying the edit —
    /// never blocks a concurrent `pin()`); only the pointer read at the start and the pointer
    /// write at the end are locked, both O(1).
    pub async fn write<R>(&self, mutate: impl FnOnce(&mut T) -> R) -> R {
        let _serialize = self.serialize.lock().await; // orders writers only; readers never wait here
        let snapshot = self.pin().await;
        let mut next = (*snapshot).clone();
        let result = mutate(&mut next);
        *self.current.lock().await = Arc::new(next);
        result
    }
}

#[cfg(test)]
mod versioned_tests {
    use super::Versioned;

    #[tokio::test]
    async fn a_pinned_snapshot_is_unaffected_by_a_write_that_happens_after_pinning() {
        let v = Versioned::new(vec![1, 2, 3]);
        let pinned = v.pin().await;
        v.write(|data| data.push(4)).await;
        // the writer's mutation is real and visible to a FRESH pin...
        assert_eq!(*v.pin().await, vec![1, 2, 3, 4]);
        // ...but the snapshot pinned BEFORE the write still reads the old state, untouched.
        assert_eq!(*pinned, vec![1, 2, 3]);
    }

    #[tokio::test]
    async fn write_never_loses_a_concurrent_writers_update_across_many_interleavings() {
        // `serialize` exists to stop two `write()` calls from both cloning the same base and one
        // clobbering the other on publish. Hammer it concurrently and check nothing was dropped.
        let v = Versioned::new(0i64);
        let mut tasks = Vec::new();
        for _ in 0..50 {
            let v = v.clone();
            tasks.push(tokio::spawn(async move {
                v.write(|n| *n += 1).await;
            }));
        }
        for t in tasks {
            t.await.unwrap();
        }
        assert_eq!(*v.pin().await, 50, "every writer's increment must land, none silently dropped");
    }

    /// The literal "never blocks on a concurrent writer" claim, demonstrated with real wall-clock
    /// concurrency rather than asserted: a writer's `mutate` closure sleeps for 200ms (standing in
    /// for something genuinely slow, e.g. lorelake chunking a large object) — that sleep happens
    /// with NO lock held on the shared pointer (see `write`'s doc), so a `pin()` racing it must
    /// return almost immediately, not after the writer finishes.
    #[tokio::test]
    async fn pin_never_waits_on_a_slow_concurrent_write() {
        use std::time::{Duration, Instant};

        let v = Versioned::new(0i64);
        let writer_v = v.clone();
        let writer = tokio::spawn(async move {
            writer_v
                .write(|n| {
                    std::thread::sleep(Duration::from_millis(200));
                    *n += 1;
                })
                .await;
        });
        // Give the writer time to actually enter its slow section before we race it.
        tokio::time::sleep(Duration::from_millis(30)).await;

        let start = Instant::now();
        let _ = v.pin().await;
        let elapsed = start.elapsed();

        writer.await.unwrap();
        assert!(
            elapsed < Duration::from_millis(100),
            "pin() took {elapsed:?} — it must not wait behind a concurrent write's slow mutation"
        );
    }
}
