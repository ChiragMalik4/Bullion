use std::sync::Arc;

use application::ports::{PasswordCheck, PasswordHasher, PasswordHasherError};
use argon2::password_hash::phc::PasswordHash as PhcHash;
use argon2::{
    Algorithm, Argon2, Params, PasswordHasher as _, PasswordVerifier as _, Version, password_hash,
};
use async_trait::async_trait;
use domain::policy::{
    HASH_OUTPUT_BYTES, HASH_SALT_BYTES, HASH_WAIT, HASHES_AT_ONCE, HASHES_WAITING, HASHING_COST,
};
use domain::{Password, PasswordHash};
use tokio::sync::Semaphore;
use tokio::task::spawn_blocking;
use tokio::time::timeout;

use super::secrets::random;

/// A stored hash with a higher cost than this was not made by Bullion.
const MAX_MEMORY_KIB: u32 = 4 * HASHING_COST.memory_kib;
const MAX_PASSES: u32 = 4 * HASHING_COST.passes;

/// Argon2id with the approved cost, on threads of its own.
///
/// Only a few hashes run at once, because each needs 19 MiB and a whole processor core, and
/// only a few more may wait. Beyond that the caller gets
/// [`Busy`](PasswordHasherError::Busy) at once.
///
/// If the caller goes away while waiting, its place is free again. A hash that has begun
/// cannot be stopped: it runs to its end and keeps its place until then, so that never more
/// than the approved number run.
#[derive(Debug, Clone)]
pub struct Argon2PasswordHasher {
    /// Running and waiting.
    admitted: Arc<Semaphore>,
    running: Arc<Semaphore>,
    /// The hash of a random password, compared for unknown users. Made like any other.
    dummy: PasswordHash,
}

impl Argon2PasswordHasher {
    /// Makes one hash, so this takes as long as a login.
    pub async fn start() -> Result<Self, PasswordHasherError> {
        let mut hasher = Self {
            admitted: Arc::new(Semaphore::new(HASHES_AT_ONCE + HASHES_WAITING)),
            running: Arc::new(Semaphore::new(HASHES_AT_ONCE)),
            dummy: PasswordHash::from_stored(String::new()),
        };
        let password = random::<32>().map_err(|_| PasswordHasherError::Failed)?;
        hasher.dummy = hasher.run(move || hash(&password)).await?;
        Ok(hasher)
    }

    /// Runs the work on a thread that may block, once it is its turn.
    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, PasswordHasherError> + Send + 'static,
    ) -> Result<T, PasswordHasherError> {
        let admitted = Arc::clone(&self.admitted).try_acquire_owned();
        let admitted = admitted.map_err(|_| PasswordHasherError::Busy)?;
        let turn = Arc::clone(&self.running).acquire_owned();
        let turn = timeout(HASH_WAIT.unsigned_abs(), turn).await;
        let turn = turn.map_err(|_| PasswordHasherError::Busy)?;
        let turn = turn.map_err(|_| PasswordHasherError::Failed)?;
        let work = spawn_blocking(move || {
            // Held by the work, not by the caller, who may be gone before it ends.
            let _places = (admitted, turn);
            work()
        });
        work.await.map_err(|_| PasswordHasherError::Failed)?
    }
}

#[async_trait]
impl PasswordHasher for Argon2PasswordHasher {
    async fn hash(&self, password: Password) -> Result<PasswordHash, PasswordHasherError> {
        self.run(move || hash(password.reveal().as_bytes())).await
    }

    async fn verify(
        &self,
        password: Password,
        stored: Option<PasswordHash>,
    ) -> Result<PasswordCheck, PasswordHasherError> {
        let is_known = stored.is_some();
        let stored = stored.unwrap_or_else(|| self.dummy.clone());
        let check = self.run(move || verify(&password, &stored)).await?;
        Ok(if is_known {
            check
        } else {
            PasswordCheck::Wrong
        })
    }
}

fn argon2() -> Result<Argon2<'static>, PasswordHasherError> {
    let cost = HASHING_COST;
    let output = Some(HASH_OUTPUT_BYTES);
    let params = Params::new(cost.memory_kib, cost.passes, cost.lanes, output);
    let params = params.map_err(|_| PasswordHasherError::Failed)?;
    Ok(Argon2::new(Algorithm::Argon2id, Version::V0x13, params))
}

fn hash(password: &[u8]) -> Result<PasswordHash, PasswordHasherError> {
    let salt: [u8; HASH_SALT_BYTES] = random().map_err(|_| PasswordHasherError::Failed)?;
    let hash = argon2()?.hash_password_with_salt(password, &salt);
    let hash = hash.map_err(|_| PasswordHasherError::Failed)?;
    Ok(PasswordHash::from_stored(hash.to_string()))
}

fn verify(
    password: &Password,
    stored: &PasswordHash,
) -> Result<PasswordCheck, PasswordHasherError> {
    let failed = |_| PasswordHasherError::Failed;
    let stored = PhcHash::new(stored.reveal()).map_err(|_| PasswordHasherError::Failed)?;
    let params = Params::try_from(&stored).map_err(failed)?;
    let is_ours = stored.algorithm.as_str() == Algorithm::Argon2id.as_str()
        && stored.version == Some(Version::V0x13.into())
        && stored.salt.is_some()
        && stored.hash.is_some()
        && params.m_cost() <= MAX_MEMORY_KIB
        && params.t_cost() <= MAX_PASSES
        && params.p_cost() == 1;
    if !is_ours {
        return Err(PasswordHasherError::Failed);
    }
    let argon2 = argon2()?;
    // Uses the cost of the stored hash, and compares in constant time.
    match argon2.verify_password(password.reveal().as_bytes(), &stored) {
        Ok(()) => {
            let today = argon2.params();
            let is_outdated = params.m_cost() != today.m_cost()
                || params.t_cost() != today.t_cost()
                || params.output_len() != today.output_len();
            Ok(PasswordCheck::Correct { is_outdated })
        }
        Err(password_hash::Error::PasswordInvalid) => Ok(PasswordCheck::Wrong),
        Err(_) => Err(PasswordHasherError::Failed),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    use tokio::task::JoinSet;
    use tokio::time::sleep;

    use super::*;

    fn password(text: &str) -> Password {
        Password::enter(text).unwrap()
    }

    #[tokio::test]
    async fn a_hash_names_the_approved_cost() {
        let hasher = Argon2PasswordHasher::start().await.unwrap();
        let hash = hasher.hash(password("any password")).await.unwrap();
        for hash in [&hash, &hasher.dummy] {
            let start = "$argon2id$v=19$m=19456,t=2,p=1$";
            assert!(hash.reveal().starts_with(start));
            let parts: Vec<_> = hash.reveal().split('$').collect();
            // 16 and 32 bytes in base64 without padding.
            assert_eq!((parts[4].len(), parts[5].len()), (22, 43));
        }
    }

    /// Otherwise the time of the answer would tell who has an account.
    #[tokio::test]
    async fn an_unknown_user_costs_a_real_comparison() {
        let mut hasher = Argon2PasswordHasher::start().await.unwrap();
        let check = hasher.verify(password("any password"), None).await;
        assert_eq!(check, Ok(PasswordCheck::Wrong));
        // Only a hasher that really reads the dummy hash notices that this one is broken.
        hasher.dummy = PasswordHash::from_stored("unreadable".to_owned());
        let check = hasher.verify(password("any password"), None).await;
        assert_eq!(check, Err(PasswordHasherError::Failed));
    }

    /// Computed with the reference implementation, through the crypto module of Node.js, for
    /// the password "password" and lower costs.
    #[tokio::test]
    async fn an_older_hash_still_works_and_is_reported() {
        let stored = "$argon2id$v=19$m=8192,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$/JZoJHegxcgnSkpyF+KjK1/VFRE3e4rVvoefco5yWqU";
        let hasher = Argon2PasswordHasher::start().await.unwrap();
        let verify = |text| {
            let stored = PasswordHash::from_stored(stored.to_owned());
            hasher.verify(password(text), Some(stored))
        };
        let outdated = PasswordCheck::Correct { is_outdated: true };
        assert_eq!(verify("password").await, Ok(outdated));
        assert_eq!(verify("Password").await, Ok(PasswordCheck::Wrong));
    }

    #[tokio::test]
    async fn a_hash_of_another_kind_is_not_computed() {
        let hasher = Argon2PasswordHasher::start().await.unwrap();
        let salt_and_hash = "AAAAAAAAAAAAAAAAAAAAAA$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
        for kind in [
            "$argon2i$v=19$m=19456,t=2,p=1$",
            "$argon2d$v=19$m=19456,t=2,p=1$",
            "$argon2id$v=16$m=19456,t=2,p=1$",
            "$argon2id$m=19456,t=2,p=1$",
            // Would need 4 GiB, 100 passes or 2 lanes.
            "$argon2id$v=19$m=4194304,t=2,p=1$",
            "$argon2id$v=19$m=19456,t=100,p=1$",
            "$argon2id$v=19$m=19456,t=2,p=2$",
        ] {
            let stored = PasswordHash::from_stored(format!("{kind}{salt_and_hash}"));
            let check = hasher.verify(password("any"), Some(stored)).await;
            assert_eq!(check, Err(PasswordHasherError::Failed), "{kind}");
        }
    }

    /// Work that runs until it is told to stop.
    struct Gate {
        running: Arc<AtomicUsize>,
        most: Arc<AtomicUsize>,
        stop: mpsc::Sender<()>,
        stopped: Arc<std::sync::Mutex<mpsc::Receiver<()>>>,
    }

    impl Gate {
        fn new() -> Self {
            let (stop, stopped) = mpsc::channel();
            Self {
                running: Arc::default(),
                most: Arc::default(),
                stop,
                stopped: Arc::new(stopped.into()),
            }
        }

        fn work(&self) -> impl FnOnce() -> Result<(), PasswordHasherError> + Send + use<> {
            let (running, most) = (Arc::clone(&self.running), Arc::clone(&self.most));
            let stopped = Arc::clone(&self.stopped);
            move || {
                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                most.fetch_max(now, Ordering::SeqCst);
                stopped.lock().unwrap().recv().unwrap();
                running.fetch_sub(1, Ordering::SeqCst);
                Ok(())
            }
        }

        async fn until_running(&self, count: usize) {
            until(|| self.running.load(Ordering::SeqCst) == count).await;
        }
    }

    /// Gives up after a while, so that a mistake fails the test instead of stopping it forever.
    async fn until(is_reached: impl Fn() -> bool) {
        let reached = async {
            while !is_reached() {
                sleep(Duration::from_millis(1)).await;
            }
        };
        let reached = timeout(Duration::from_secs(20), reached).await;
        reached.expect("the expected state is never reached");
    }

    fn fill(hasher: &Argon2PasswordHasher, gate: &Gate, count: usize) -> JoinSet<bool> {
        let mut tasks = JoinSet::new();
        for _ in 0..count {
            let (hasher, work) = (hasher.clone(), gate.work());
            tasks.spawn(async move { hasher.run(work).await.is_ok() });
        }
        tasks
    }

    async fn until_waiting(hasher: &Argon2PasswordHasher, free: usize) {
        until(|| hasher.admitted.available_permits() == free).await;
    }

    #[tokio::test]
    async fn four_run_sixteen_wait_and_the_next_is_refused_at_once() {
        let hasher = Argon2PasswordHasher::start().await.unwrap();
        let gate = Gate::new();
        let tasks = fill(&hasher, &gate, 20);
        gate.until_running(4).await;
        until_waiting(&hasher, 0).await;
        let refused = hasher.hash(password("one too many"));
        let refused = timeout(Duration::from_millis(500), refused).await;
        assert_eq!(refused.unwrap().unwrap_err(), PasswordHasherError::Busy);
        for _ in 0..20 {
            gate.stop.send(()).unwrap();
        }
        assert!(tasks.join_all().await.into_iter().all(|worked| worked));
        assert_eq!(gate.most.load(Ordering::SeqCst), 4);
        assert_eq!(hasher.admitted.available_permits(), 20);
        assert_eq!(hasher.running.available_permits(), 4);
    }

    #[tokio::test]
    async fn waiting_ends_after_two_seconds() {
        let hasher = Argon2PasswordHasher::start().await.unwrap();
        let gate = Gate::new();
        let running = fill(&hasher, &gate, 4);
        gate.until_running(4).await;
        let start = std::time::Instant::now();
        let waited = hasher.hash(password("waits for a place")).await;
        assert_eq!(waited.unwrap_err(), PasswordHasherError::Busy);
        assert!((1_900..4_000).contains(&start.elapsed().as_millis()));
        assert_eq!(hasher.admitted.available_permits(), 16);
        for _ in 0..4 {
            gate.stop.send(()).unwrap();
        }
        assert!(running.join_all().await.into_iter().all(|worked| worked));
    }

    #[tokio::test]
    async fn a_cancelled_caller_frees_a_waiting_place_but_not_a_running_one() {
        let hasher = Argon2PasswordHasher::start().await.unwrap();
        let gate = Gate::new();
        let mut running = fill(&hasher, &gate, 4);
        gate.until_running(4).await;
        let mut waiting = fill(&hasher, &gate, 16);
        until_waiting(&hasher, 0).await;
        waiting.shutdown().await;
        until_waiting(&hasher, 16).await;
        // The callers of the running ones go away too, but the work goes on.
        running.shutdown().await;
        sleep(Duration::from_millis(50)).await;
        assert_eq!(hasher.running.available_permits(), 0);
        assert_eq!(gate.running.load(Ordering::SeqCst), 4);
        for _ in 0..4 {
            gate.stop.send(()).unwrap();
        }
        until_waiting(&hasher, 20).await;
        assert_eq!(gate.most.load(Ordering::SeqCst), 4);
        assert!(hasher.hash(password("works again")).await.is_ok());
    }

    #[tokio::test]
    async fn work_that_panics_frees_its_place() {
        let hasher = Argon2PasswordHasher::start().await.unwrap();
        for _ in 0..25 {
            let result = hasher
                .run(|| -> Result<(), _> { panic!("on purpose") })
                .await;
            assert_eq!(result, Err(PasswordHasherError::Failed));
        }
        assert_eq!(hasher.admitted.available_permits(), 20);
    }

    /// With one thread for all tasks, a hash on that thread would stop the timer.
    #[tokio::test(flavor = "current_thread")]
    async fn hashing_does_not_block_other_tasks() {
        let hasher = Argon2PasswordHasher::start().await.unwrap();
        let mut ticks = 0;
        let hash = hasher.hash(password("takes a while"));
        tokio::pin!(hash);
        loop {
            tokio::select! {
                biased;
                hash = &mut hash => break assert!(hash.is_ok()),
                () = sleep(Duration::from_millis(1)) => ticks += 1,
            }
        }
        assert!(ticks > 0);
    }
}
