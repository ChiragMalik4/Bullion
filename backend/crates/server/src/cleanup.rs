//! Removes old records once in a while. No request and no readiness depends on it.

use std::time::Duration;

use application::ports::OldRecords;
use application::{CleanUpReport, CleanedUp};
use domain::policy::{CLEAN_UP_FIRST_RUN, CLEAN_UP_PAUSE};
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::sleep;
use tracing::{debug, info, warn};

#[derive(Debug, Clone, Copy)]
pub struct Schedule {
    /// Before the first run.
    pub first: Duration,
    /// After the end of each run, so that two never overlap.
    pub pause: Duration,
}

pub const SCHEDULE: Schedule = Schedule {
    first: CLEAN_UP_FIRST_RUN.unsigned_abs(),
    pause: CLEAN_UP_PAUSE.unsigned_abs(),
};

/// Ends at the first request to stop. A run that is not finished is dropped then, and PostgreSQL
/// rolls its batch back: the next run finds the same records again.
pub async fn repeat<R>(schedule: Schedule, mut signals: watch::Receiver<u32>, run: impl Fn() -> R)
where
    R: Future<Output = CleanUpReport> + Send + 'static,
{
    let mut pause = schedule.first;
    loop {
        tokio::select! {
            biased;
            () = stopped(&mut signals) => return,
            () = sleep(pause) => {}
        }
        // A task of its own, so that a panic ends only this run. Ends with the set.
        let mut task = JoinSet::new();
        task.spawn(run());
        let finished = tokio::select! {
            biased;
            () = stopped(&mut signals) => None,
            finished = task.join_next() => finished,
        };
        match finished {
            None => return task.shutdown().await,
            Some(Ok(report)) => log(&report),
            // The panic itself has been logged with its place.
            Some(Err(_)) => warn!("the clean-up ended with a panic"),
        }
        pause = schedule.pause;
    }
}

/// Also if nobody can ask for it any more.
async fn stopped(signals: &mut watch::Receiver<u32>) {
    let _ = signals.wait_for(|count| *count > 0).await;
}

const fn name(records: OldRecords) -> &'static str {
    match records {
        OldRecords::UsedRefreshTokens => "used_tokens",
        OldRecords::ExpiredSessions => "sessions",
        OldRecords::EmailCodes => "codes",
        OldRecords::WrongEmailCodes => "wrong_codes",
    }
}

/// One line for each run, with numbers only.
fn log(report: &CleanUpReport) {
    let removed = |records| {
        let kinds = report.kinds.iter().filter(|kind| kind.records == records);
        kinds.map(|kind| kind.removed).sum::<usize>()
    };
    let names = |is_wanted: fn(&CleanedUp) -> bool| {
        let kinds = report.kinds.iter().filter(|kind| is_wanted(kind));
        let names: Vec<_> = kinds.map(|kind| name(kind.records)).collect();
        names.join(", ")
    };
    let failed = names(|kind| kind.has_failed);
    let left = names(|kind| kind.may_be_left);
    // JSON writes a longer number as text.
    let duration_ms = u64::try_from(report.duration.as_millis()).unwrap_or(u64::MAX);
    // The level of a line cannot be chosen while the program runs.
    macro_rules! line {
        ($level:ident) => {
            $level!(
                used_tokens = removed(OldRecords::UsedRefreshTokens),
                sessions = removed(OldRecords::ExpiredSessions),
                codes = removed(OldRecords::EmailCodes),
                wrong_codes = removed(OldRecords::WrongEmailCodes),
                failed,
                left,
                duration_ms,
                "clean-up finished"
            )
        };
    }
    if !failed.is_empty() || !left.is_empty() {
        line!(warn);
    } else if report.kinds.iter().any(|kind| kind.removed > 0) {
        line!(info);
    } else {
        line!(debug);
    }
}

#[cfg(test)]
mod tests {
    use std::io::{self, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    use serde_json::Value;
    use tokio::sync::mpsc;
    use tokio::task::JoinHandle;
    use tokio::time::timeout;
    use tracing::subscriber::with_default;
    use tracing_subscriber::fmt;

    use super::*;

    const PATIENCE: Duration = Duration::from_secs(10);
    const SHORT: Duration = Duration::from_millis(300);
    /// Nobody waits that long here.
    const NEVER: Duration = Duration::from_secs(3_600);

    const KINDS: [OldRecords; 4] = [
        OldRecords::UsedRefreshTokens,
        OldRecords::ExpiredSessions,
        OldRecords::EmailCodes,
        OldRecords::WrongEmailCodes,
    ];

    fn report() -> CleanUpReport {
        CleanUpReport {
            kinds: KINDS.map(|records| CleanedUp {
                records,
                removed: 0,
                has_failed: false,
                may_be_left: false,
            }),
            duration: Duration::from_millis(96),
        }
    }

    /// The loop, and when each of its runs began.
    struct Program {
        stop: watch::Sender<u32>,
        begun: mpsc::UnboundedReceiver<Instant>,
        ended: JoinHandle<()>,
        start: Instant,
    }

    impl Program {
        fn start<R>(first: Duration, pause: Duration, work: impl Fn() -> R + Send + 'static) -> Self
        where
            R: Future<Output = CleanUpReport> + Send + 'static,
        {
            let (stop, signals) = watch::channel(0);
            let (begin, begun) = mpsc::unbounded_channel();
            let run = move || {
                begin.send(Instant::now()).unwrap();
                work()
            };
            let start = Instant::now();
            let ended = tokio::spawn(repeat(Schedule { first, pause }, signals, run));
            Self {
                stop,
                begun,
                ended,
                start,
            }
        }

        async fn next(&mut self) -> Instant {
            let begun = timeout(PATIENCE, self.begun.recv()).await;
            let begun = begun.expect("no other run");
            assert!(begun.is_some(), "the loop has ended by itself");
            begun.unwrap()
        }

        /// Ends the loop, which must not begin anything else.
        async fn stop(mut self) {
            self.stop.send_modify(|count| *count += 1);
            let ended = timeout(PATIENCE, self.ended).await;
            ended.expect("the loop does not end").unwrap();
            assert_eq!(self.begun.recv().await, None, "another run after the stop");
        }
    }

    /// Counts how many are alive.
    struct Alive(Arc<AtomicUsize>);

    impl Alive {
        fn new(count: &Arc<AtomicUsize>) -> Self {
            count.fetch_add(1, Ordering::SeqCst);
            Self(count.clone())
        }
    }

    impl Drop for Alive {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn the_schedule_is_the_approved_one() {
        assert_eq!(SCHEDULE.first, Duration::from_secs(60));
        assert_eq!(SCHEDULE.pause, Duration::from_secs(3_600));
    }

    #[tokio::test]
    async fn the_first_run_and_every_other_wait_for_their_pause() {
        let mut program = Program::start(SHORT, SHORT * 2, async || report());
        let start = program.start;
        let times = [
            program.next().await,
            program.next().await,
            program.next().await,
        ];
        assert!(times[0] - start >= SHORT);
        assert!(times[1] - times[0] >= SHORT * 2);
        assert!(times[2] - times[1] >= SHORT * 2);
        program.stop().await;

        let mut program = Program::start(Duration::ZERO, NEVER, async || report());
        program.next().await;
        tokio::time::sleep(SHORT).await;
        assert!(program.begun.try_recv().is_err(), "the pause was not kept");
        program.stop().await;
    }

    #[tokio::test]
    async fn a_long_run_is_followed_by_a_whole_pause() {
        let (alive, most) = (Arc::default(), Arc::new(AtomicUsize::new(0)));
        let seen = most.clone();
        let work = move || {
            let one = Alive::new(&alive);
            seen.fetch_max(alive.load(Ordering::SeqCst), Ordering::SeqCst);
            async move {
                let _one = one;
                sleep(SHORT * 3).await;
                report()
            }
        };
        let mut program = Program::start(Duration::ZERO, SHORT, work);
        let (first, second) = (program.next().await, program.next().await);
        assert!(second - first >= SHORT * 4);
        program.next().await;
        assert_eq!(most.load(Ordering::SeqCst), 1);
        program.stop().await;
    }

    #[tokio::test]
    async fn a_panic_ends_only_its_run() {
        let runs = AtomicUsize::new(0);
        let work = move || {
            let number = runs.fetch_add(1, Ordering::SeqCst);
            async move {
                assert_ne!(number, 0, "planned");
                report()
            }
        };
        let mut program = Program::start(Duration::ZERO, SHORT, work);
        let (first, second) = (program.next().await, program.next().await);
        assert!(second - first >= SHORT);
        program.next().await;
        program.stop().await;
    }

    #[tokio::test]
    async fn a_stop_ends_a_pause_at_once() {
        let program = Program::start(NEVER, NEVER, async || report());
        sleep(SHORT).await;
        program.stop().await;
        let mut program = Program::start(Duration::ZERO, NEVER, async || report());
        program.next().await;
        program.stop().await;
        // Nobody is left who could ask for it.
        let program = Program::start(NEVER, NEVER, async || report());
        drop(program.stop);
        timeout(PATIENCE, program.ended).await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn a_stop_drops_a_run_that_never_ends() {
        let alive = Arc::new(AtomicUsize::new(0));
        let count = alive.clone();
        let work = move || {
            let one = Alive::new(&count);
            async move {
                let _one = one;
                std::future::pending().await
            }
        };
        let mut program = Program::start(Duration::ZERO, Duration::ZERO, work);
        program.next().await;
        assert_eq!(alive.load(Ordering::SeqCst), 1);
        program.stop().await;
        assert_eq!(alive.load(Ordering::SeqCst), 0, "the run goes on");
    }

    #[derive(Clone, Default)]
    struct Memory(Arc<Mutex<Vec<u8>>>);

    impl Write for Memory {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// The only line that a report leaves.
    fn logged(report: &CleanUpReport) -> Value {
        let memory = Memory::default();
        let writer = memory.clone();
        let lines = fmt().json().flatten_event(true);
        let lines = lines.with_max_level(tracing::Level::TRACE);
        let subscriber = lines.with_writer(move || writer.clone()).finish();
        with_default(subscriber, || log(report));
        let bytes = memory.0.lock().unwrap().clone();
        serde_json::from_slice(&bytes).unwrap()
    }

    #[test]
    fn each_run_leaves_one_line_with_numbers() {
        let line = logged(&report());
        assert_eq!(
            (&line["level"], &line["message"]),
            (&"DEBUG".into(), &"clean-up finished".into())
        );
        assert_eq!((&line["failed"], &line["left"]), (&"".into(), &"".into()));
        assert_eq!(line["duration_ms"], 96);

        let mut some = report();
        for (kind, removed) in some.kinds.iter_mut().zip([812, 3, 14, 5]) {
            kind.removed = removed;
        }
        let line = logged(&some);
        assert_eq!(line["level"], "INFO");
        let names = ["used_tokens", "sessions", "codes", "wrong_codes"];
        assert_eq!(
            names.map(|name| line[name].as_u64()),
            [812, 3, 14, 5].map(Some)
        );
        for (place, name) in names.into_iter().enumerate() {
            let mut only = report();
            only.kinds[place].removed = 1;
            assert_eq!(logged(&only)["level"], "INFO", "{name}");
            let mut failed = some;
            failed.kinds[place].has_failed = true;
            let line = logged(&failed);
            assert_eq!(line["level"], "WARN", "{name}");
            assert_eq!((&line["failed"], &line["left"]), (&name.into(), &"".into()));
            let mut limited = some;
            limited.kinds[place].may_be_left = true;
            let line = logged(&limited);
            assert_eq!(line["level"], "WARN", "{name}");
            assert_eq!((&line["failed"], &line["left"]), (&"".into(), &name.into()));
        }
        let mut all = report();
        for kind in &mut all.kinds {
            kind.has_failed = true;
        }
        let line = logged(&all);
        assert_eq!(line["failed"], "used_tokens, sessions, codes, wrong_codes");
    }
}
