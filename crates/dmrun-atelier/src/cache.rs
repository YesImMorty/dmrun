//! Versioned cache. Readers share completed values, while misses for the
//! same version share one build. Neither waiting nor building holds a map lock.
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

struct Entry<S, V> {
    stamp: S,
    used: AtomicU64,
    value: Arc<V>,
}

struct Flight<S, V> {
    stamp: S,
    result: OnceLock<anyhow::Result<Arc<V>>>,
}

struct State<K, S, V> {
    ready: HashMap<K, Entry<S, V>>,
    building: HashMap<K, Arc<Flight<S, V>>>,
}

pub(crate) struct Cache<K, S, V> {
    state: RwLock<State<K, S, V>>,
    clock: AtomicU64,
    capacity: usize,
}

impl<K: Eq + Hash + Clone, S: Eq + Clone, V> Cache<K, S, V> {
    pub fn new(capacity: usize) -> Self {
        Self {
            state: RwLock::new(State {
                ready: HashMap::new(),
                building: HashMap::new(),
            }),
            clock: AtomicU64::new(0),
            capacity,
        }
    }

    pub fn load(
        &self,
        key: &K,
        stamp: S,
        refresh: bool,
        build: impl FnOnce() -> anyhow::Result<V>,
    ) -> anyhow::Result<Arc<V>> {
        let hit = |state: &State<K, S, V>| {
            let entry = state.ready.get(key)?;
            if refresh || entry.stamp != stamp {
                return None;
            }
            entry.used.store(
                self.clock.fetch_add(1, Ordering::Relaxed),
                Ordering::Relaxed,
            );
            Some(Arc::clone(&entry.value))
        };
        if let Some(value) = hit(&self.state.read().unwrap_or_else(|e| e.into_inner())) {
            return Ok(value);
        }
        let flight = {
            let mut state = self.state.write().unwrap_or_else(|e| e.into_inner());
            if let Some(value) = hit(&state) {
                return Ok(value);
            }
            if let Some(flight) = state.building.get(key).filter(|f| f.stamp == stamp) {
                Arc::clone(flight)
            } else {
                let flight = Arc::new(Flight {
                    stamp,
                    result: OnceLock::new(),
                });
                state.building.insert(key.clone(), Arc::clone(&flight));
                flight
            }
        };
        let result = flight.result.get_or_init(|| {
            let result = build().map(Arc::new);
            let mut state = self.state.write().unwrap_or_else(|e| e.into_inner());
            // A newer file version may have replaced our flight during I/O.
            if state
                .building
                .get(key)
                .is_some_and(|f| Arc::ptr_eq(f, &flight))
            {
                state.building.remove(key);
                if let Ok(value) = &result {
                    let evicted = self.evict(&mut state.ready, key);
                    let previous = state.ready.insert(
                        key.clone(),
                        Entry {
                            stamp: flight.stamp.clone(),
                            used: AtomicU64::new(self.clock.fetch_add(1, Ordering::Relaxed)),
                            value: Arc::clone(value),
                        },
                    );
                    drop(state);
                    drop((evicted, previous));
                }
            }
            result
        });
        result
            .as_ref()
            .map(Arc::clone)
            .map_err(|err| anyhow::anyhow!("{err}"))
    }

    // Batch eviction amortizes the age scan on large frame caches. Use
    // timestamps instead of copying thousands of paths and color strings.
    fn evict(&self, ready: &mut HashMap<K, Entry<S, V>>, key: &K) -> Vec<Entry<S, V>> {
        if ready.len() < self.capacity || ready.contains_key(key) {
            return Vec::new();
        }
        let batch = if self.capacity >= 1024 {
            self.capacity / 8
        } else {
            1
        };
        let mut ages: Vec<_> = ready
            .values()
            .map(|v| v.used.load(Ordering::Relaxed))
            .collect();
        let cutoff = *ages.select_nth_unstable(batch - 1).1;
        ready
            .extract_if(|_, entry| entry.used.load(Ordering::Relaxed) <= cutoff)
            .map(|(_, entry)| entry)
            .collect()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.state.read().unwrap().ready.len()
    }
}

#[test]
fn deduplicates_misses_and_retries_failed_builds() {
    let cache = Cache::new(2);
    let builds = AtomicU64::new(0);
    let start = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                start.wait();
                let value = cache
                    .load(&1, 0, false, || {
                        builds.fetch_add(1, Ordering::Relaxed);
                        cache.load(&2, 0, false, || Ok(7))?;
                        Ok(5)
                    })
                    .unwrap();
                assert_eq!(*value, 5);
            });
        }
    });
    assert_eq!(builds.load(Ordering::Relaxed), 1);
    assert!(cache
        .load(&1, 1, false, || anyhow::bail!("failed"))
        .is_err());
    assert_eq!(*cache.load(&1, 1, false, || Ok(6)).unwrap(), 6);
    assert_eq!(*cache.load(&1, 1, true, || Ok(8)).unwrap(), 8);
}

#[test]
fn old_build_cannot_overwrite_newer_stamp() {
    let cache = Cache::new(1);
    let old = cache
        .load(&1, 1, false, || {
            assert_eq!(*cache.load(&1, 2, false, || Ok(2)).unwrap(), 2);
            Ok(1)
        })
        .unwrap();
    assert_eq!(*old, 1);
    assert_eq!(*cache.load(&1, 2, false, || unreachable!()).unwrap(), 2);
}
