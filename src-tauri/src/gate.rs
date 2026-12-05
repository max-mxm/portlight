//! One stop at a time, and a force stop only after a normal stop resisted.
use crate::{actions::Scope, i18n::l, model::StopResult};
use std::{
    collections::HashSet,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, MutexGuard, PoisonError,
    },
};

/// What a normal stop must have resisted before it can be forced.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum StopKey {
    /// A service stopped with this scope.
    Service(Scope, String),
    /// A process or an application of the Processes view.
    Activity(String),
}

impl StopKey {
    /// A project group stops each process with its launcher: it shares the
    /// key of a launcher stop from the service row, in both directions.
    pub fn group(id: &str) -> Self {
        Self::Service(Scope::Group, id.to_owned())
    }
}

/// A lock that outlives a panic in another thread: the data stays usable.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
pub struct StopGate {
    busy: AtomicBool,
    resistant: Mutex<HashSet<StopKey>>,
}

/// Frees the gate when the stop ends, whatever the outcome.
struct Busy<'a>(&'a AtomicBool);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl StopGate {
    /// Runs `stop` outside the UI thread. `keys` are what the stop covers: a
    /// force stop needs every one of them to have resisted a normal stop.
    /// Afterwards only the keys `stop` reports as resisting again are kept.
    pub async fn run<F>(
        &self,
        keys: Vec<StopKey>,
        force: bool,
        stop: F,
    ) -> Result<StopResult, String>
    where
        F: FnOnce() -> Result<(StopResult, Vec<StopKey>), String> + Send + 'static,
    {
        if force {
            let resistant = lock(&self.resistant);
            if keys.is_empty() || keys.iter().any(|k| !resistant.contains(k)) {
                return Err(l(
                    "Try a normal stop first.",
                    "Essayez d’abord un arrêt normal.",
                )
                .into());
            }
        }
        if self
            .busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err(l(
                "A stop is already in progress. Please wait a moment.",
                "Un arrêt est déjà en cours. Patientez un instant.",
            )
            .into());
        }
        let _busy = Busy(&self.busy);
        let (result, resisting) = tauri::async_runtime::spawn_blocking(stop)
            .await
            .map_err(|e| e.to_string())??;
        let mut resistant = lock(&self.resistant);
        for key in &keys {
            resistant.remove(key);
        }
        resistant.extend(resisting);
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stopped(ok: bool) -> StopResult {
        StopResult {
            stopped: ok,
            message: String::new(),
            remaining_ports: vec![],
        }
    }

    #[test]
    fn force_only_after_a_resisted_stop() {
        tauri::async_runtime::block_on(async {
            let gate = StopGate::default();
            let key = StopKey::group("a");
            assert!(gate
                .run(vec![key.clone()], true, || Ok((stopped(true), vec![])))
                .await
                .is_err());
            let resisted = key.clone();
            gate.run(vec![key.clone()], false, move || {
                Ok((stopped(false), vec![resisted]))
            })
            .await
            .unwrap();
            // A row launcher stop and a project group stop share the key.
            assert!(lock(&gate.resistant).contains(&StopKey::Service(Scope::Group, "a".into())));
            gate.run(vec![key.clone()], true, || Ok((stopped(true), vec![])))
                .await
                .unwrap();
            assert!(lock(&gate.resistant).is_empty());
            // A failed stop frees the gate too.
            assert!(gate
                .run(vec![], false, || Err("boom".into()))
                .await
                .is_err());
            assert!(!gate.busy.load(Ordering::SeqCst));
        });
    }
}
