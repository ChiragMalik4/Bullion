use std::thread;

use uuid::Uuid;

use super::*;
use crate::ports::CommitError;
use crate::test_support::fakes::ManualClock;

fn limiter() -> (Arc<ManualClock>, Arc<RateLimiter>) {
    let clock = Arc::new(ManualClock::default());
    (clock.clone(), Arc::new(RateLimiter::new(clock)))
}

fn small(capacity: usize) -> (Arc<ManualClock>, Arc<RateLimiter>) {
    let clock = Arc::new(ManualClock::default());
    let limiter = RateLimiter::with_capacity(clock.clone(), capacity, capacity, capacity);
    (clock, Arc::new(limiter))
}

fn client(address: &str) -> ClientNetwork {
    ClientNetwork::of(address.parse().unwrap())
}

fn v4(number: u32) -> ClientNetwork {
    ClientNetwork(Network::V4(number))
}

fn email(text: &str) -> EmailAddress {
    EmailAddress::parse(text).unwrap()
}

fn user(number: u128) -> UserId {
    UserId::from_uuid(Uuid::from_u128(number))
}

/// A login with a wrong password. Returns the delay, or `None` if it was refused.
fn fail(limiter: &RateLimiter, client: ClientNetwork, address: &str) -> Option<u64> {
    let attempt = limiter.begin_login(client, &email(address)).ok()?;
    Some(attempt.delay.as_secs())
}

const MINUTE: Duration = Duration::from_secs(60);
const QUARTER: Duration = Duration::from_secs(15 * 60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const NANO: Duration = Duration::from_nanos(1);

#[test]
fn ten_authentication_requests_a_minute() {
    let (clock, limiter) = limiter();
    let (one, other) = (client("192.0.2.1"), client("192.0.2.2"));
    for _ in 0..10 {
        assert_eq!(limiter.auth_request(one), Ok(()));
    }
    for _ in 0..1_000 {
        let refused = limiter.auth_request(one).unwrap_err();
        assert_eq!(refused.retry_after, MINUTE);
    }
    assert_eq!(limiter.auth_request(other), Ok(()));
    clock.set(MINUTE - NANO);
    assert_eq!(limiter.auth_request(one).unwrap_err().retry_after, NANO);
    clock.set(MINUTE);
    assert_eq!(limiter.auth_request(one), Ok(()));
}

#[test]
fn three_hundred_requests_a_minute_for_each_user() {
    let (clock, limiter) = &limiter();
    let accepted = |id| (0..400).filter(move |_| limiter.user_request(user(id)).is_ok());

    assert_eq!(accepted(1).count(), 300);
    assert_eq!(accepted(2).count(), 300);
    clock.set(MINUTE - NANO);
    assert_eq!(accepted(1).count(), 0);
    clock.set(MINUTE);
    assert_eq!(accepted(1).count(), 300);
}

#[test]
fn a_network_is_an_ipv4_address_or_a_64_of_ipv6() {
    assert_ne!(client("192.0.2.1"), client("192.0.2.2"));
    assert_eq!(client("192.0.2.1"), client("::ffff:192.0.2.1"));
    assert_eq!(client("2001:db8:1:2::1"), client("2001:db8:1:2:ffff::9"));
    assert_ne!(client("2001:db8:1:2::1"), client("2001:db8:1:3::1"));
}

#[test]
fn five_failures_block_only_that_email_from_that_network() {
    let (clock, limiter) = limiter();
    let (home, away) = (client("192.0.2.1"), client("192.0.2.2"));
    for _ in 0..5 {
        assert_eq!(fail(&limiter, home, "asha@example.com"), Some(0));
    }
    assert_eq!(fail(&limiter, home, "asha@example.com"), None);
    // Another spelling is the same address.
    assert_eq!(fail(&limiter, home, "ASHA@example.com"), None);
    assert_eq!(fail(&limiter, home, "ravi@example.com"), Some(0));
    assert_eq!(fail(&limiter, away, "asha@example.com"), Some(0));
    clock.set(QUARTER - NANO);
    assert_eq!(fail(&limiter, home, "asha@example.com"), None);
    clock.set(QUARTER);
    assert_eq!(fail(&limiter, home, "asha@example.com"), Some(0));
}

#[test]
fn thirty_failures_block_a_network_for_every_email() {
    let (clock, limiter) = limiter();
    let attacker = client("192.0.2.1");
    let failed = (0..100).filter(|n| {
        let address = format!("user{n}@example.com");
        fail(&limiter, attacker, &address).is_some()
    });
    assert_eq!(failed.count(), 30);
    clock.set(QUARTER);
    assert_eq!(fail(&limiter, attacker, "asha@example.com"), Some(0));
}

/// The victim keeps access while thousands of networks guess.
#[test]
fn an_attack_from_everywhere_delays_the_victim_but_never_refuses() {
    let (_clock, limiter) = limiter();
    let delays: Vec<_> = (0..2_000)
        .map(|n| fail(&limiter, v4(n), "asha@example.com").unwrap())
        .collect();
    assert!(delays[..10].iter().all(|delay| *delay == 0));
    assert!(delays[10..20].iter().all(|delay| *delay == 1));
    assert!(delays[20..40].iter().all(|delay| *delay == 2));
    assert!(delays[40..].iter().all(|delay| *delay == 4));
    let home = client("2001:db8::1");
    for _ in 0..100 {
        let login = limiter.begin_login(home, &email("asha@example.com"));
        let login = login.unwrap();
        assert_eq!(login.delay, Duration::from_secs(4));
        limiter.forgive(login);
    }
    // Nobody else is slower.
    assert_eq!(fail(&limiter, home, "ravi@example.com"), Some(0));
}

/// The limiter never learns whether an account exists, so it cannot treat it differently.
#[test]
fn a_refused_login_is_not_counted_anywhere() {
    let (_clock, limiter) = limiter();
    let home = client("192.0.2.1");
    let asked = (0..100).filter(|_| fail(&limiter, home, "asha@example.com").is_some());
    assert_eq!(asked.count(), 5);
    // Otherwise the network would have reached its 30 failures.
    let others = (0..100).filter(|n| {
        let address = format!("user{n}@example.com");
        fail(&limiter, home, &address).is_some()
    });
    assert_eq!(others.count(), 25);
}

#[test]
fn a_successful_login_does_not_count_but_earlier_failures_do() {
    let (_clock, limiter) = limiter();
    let home = client("192.0.2.1");
    let address = email("asha@example.com");
    for _ in 0..4 {
        assert!(fail(&limiter, home, "asha@example.com").is_some());
    }
    for _ in 0..100 {
        let login = limiter.begin_login(home, &address).unwrap();
        limiter.forgive(login);
    }
    // A cancelled request drops its attempt, which stays counted.
    drop(limiter.begin_login(home, &address).unwrap());
    assert!(limiter.begin_login(home, &address).is_err());
}

#[test]
fn a_clock_that_goes_back_shortens_nothing() {
    let (clock, limiter) = limiter();
    let one = client("192.0.2.1");
    clock.set(MINUTE);
    for _ in 0..10 {
        assert!(limiter.auth_request(one).is_ok());
    }
    clock.set(Duration::ZERO);
    assert_eq!(limiter.auth_request(one).unwrap_err().retry_after, MINUTE);
    clock.set(2 * MINUTE);
    assert!(limiter.auth_request(one).is_ok());
}

#[test]
fn parallel_requests_never_exceed_a_limit() {
    let (_clock, limiter) = limiter();
    let count = |ask: &(dyn Fn() -> bool + Sync)| {
        thread::scope(|scope| {
            let ask = || (0..500).filter(|_| ask()).count();
            let threads: Vec<_> = (0..8).map(|_| scope.spawn(ask)).collect();
            threads
                .into_iter()
                .map(|t| t.join().unwrap())
                .sum::<usize>()
        })
    };
    let one = client("192.0.2.1");
    assert_eq!(count(&|| limiter.auth_request(one).is_ok()), 10);
    assert_eq!(count(&|| limiter.user_request(user(1)).is_ok()), 300);
    let login = || fail(&limiter, one, "asha@example.com").is_some();
    assert_eq!(count(&login), 5);
}

#[test]
fn parallel_requests_never_exceed_the_shared_allowance_of_a_full_table() {
    let (_clock, limiter) = small(100);
    for number in 0..100 {
        assert!(limiter.auth_request(v4(number)).is_ok());
    }
    let accepted: usize = thread::scope(|scope| {
        let limiter = &limiter;
        let ask = |first: u32| {
            move || {
                let new = first..first + 500;
                new.filter(|n| limiter.auth_request(v4(*n)).is_ok()).count()
            }
        };
        let threads: Vec<_> = (1..9).map(|n| scope.spawn(ask(n * 1_000))).collect();
        threads.into_iter().map(|t| t.join().unwrap()).sum()
    });
    assert_eq!(accepted, 100);
}

/// Ends with a failure if there is no limit, instead of using more and more memory.
fn until_refused(mut is_allowed: impl FnMut() -> bool) {
    assert!((0..10_000).any(|_| !is_allowed()), "there is no limit");
}

/// Fills every table to its approved size.
#[test]
fn a_deliberately_filled_limiter_stays_within_its_memory_and_keeps_every_restriction() {
    let (clock, limiter) = limiter();
    let guilty = client("192.0.2.1");
    until_refused(|| limiter.auth_request(guilty).is_ok());
    until_refused(|| fail(&limiter, guilty, "asha@example.com").is_some());
    until_refused(|| limiter.user_request(user(1)).is_ok());
    for event in EVENTS {
        until_refused(|| count(&limiter, guilty, 1, event));
    }
    clock.set(Duration::from_secs(1));

    let moment: Moment = 1_000_000_000;
    let mut tables = limiter.tables.lock().unwrap();
    tables.now = moment;
    let mut most = 0;
    for table in tables.all() {
        // One event is enough: it already reserves the space for all events of its key.
        let mut keys = 0..;
        while !table.is_full() {
            let key = keys.next().unwrap();
            table.record_latest([key, 0], moment).unwrap();
        }
        until_refused(|| {
            let is_allowed = table.wait(&[u64::MAX, 0], moment).is_none();
            if is_allowed {
                table.record([u64::MAX, 0], moment);
            }
            is_allowed
        });
        most += table.bytes();
    }
    assert!(most <= MOST_BYTES && MOST_BYTES <= LIMITER_MAX_BYTES);
    // Not a limit that is so generous that it says nothing.
    assert!(most > MOST_BYTES / 3, "{most} of {MOST_BYTES}");
    drop(tables);

    // Everything that was refused before still is, and new clients are refused too.
    assert!(limiter.auth_request(guilty).is_err());
    assert_eq!(fail(&limiter, guilty, "asha@example.com"), None);
    assert!(limiter.user_request(user(1)).is_err());
    let newcomer = client("198.51.100.7");
    assert!(limiter.auth_request(newcomer).is_err());
    assert_eq!(fail(&limiter, newcomer, "new@example.com"), None);
    assert!(limiter.user_request(user(2)).is_err());
    // Except for resets, where newcomers have only the limits of the user.
    for event in EVENTS {
        assert!(!limiter.allows_reset(guilty, user(1), event));
        until_allowed(100, || count(&limiter, newcomer, 1, event));
        assert_eq!(limiter.resets(newcomer, user(1), event), None);
    }

    // It recovers by itself, and gives the memory of the entries back.
    clock.set(Duration::from_secs(1) + QUARTER);
    assert!(limiter.auth_request(guilty).is_ok());
    assert_eq!(fail(&limiter, guilty, "asha@example.com"), Some(0));
    assert!(limiter.user_request(user(1)).is_ok());
    let mut tables = limiter.tables.lock().unwrap();
    let left: usize = tables.all().into_iter().map(|table| table.bytes()).sum();
    assert!(left < most / 2, "{left} of {most}");
    drop(tables);
    clock.set(Duration::from_secs(1) + DAY);
    for event in EVENTS {
        assert!(count(&limiter, guilty, 1, event));
        assert_eq!(limiter.resets(guilty, user(1), event), Some(1));
    }
}

#[test]
fn a_flood_from_one_version_of_ip_does_not_affect_the_other() {
    let (_clock, limiter) = small(50);
    let accepted = (0..5_000_u64).filter(|n| {
        let network = ClientNetwork(Network::V6(*n));
        limiter.auth_request(network).is_ok()
    });
    assert_eq!(accepted.count(), 50 + 100);
    assert!(limiter.auth_request(client("2001:db8::1")).is_err());
    for number in 0..50 {
        assert!(limiter.auth_request(v4(number)).is_ok());
    }
}

#[test]
fn without_room_for_an_email_its_logins_get_the_longest_delay() {
    let (_clock, limiter) = small(2);
    assert_eq!(fail(&limiter, v4(1), "a@example.com"), Some(0));
    assert_eq!(fail(&limiter, v4(2), "b@example.com"), Some(0));
    // From the other version, whose own tables have room.
    let home = client("2001:db8::1");
    assert_eq!(fail(&limiter, home, "asha@example.com"), Some(4));
    assert_eq!(fail(&limiter, home, "a@example.com"), Some(0));
    let login = limiter.begin_login(home, &email("asha@example.com"));
    limiter.forgive(login.unwrap());
}

const EVENTS: [ResetEvent; 2] = [ResetEvent::Email, ResetEvent::WrongCode];

/// Asks and, if allowed, counts an event that is stored. As a service does it.
fn count(limiter: &Arc<RateLimiter>, client: ClientNetwork, id: u128, event: ResetEvent) -> bool {
    let is_allowed = limiter.allows_reset(client, user(id), event);
    if is_allowed {
        let counted = limiter.count_reset(client, user(id), event);
        assert_eq!(commit(counted, Ok(())), Ok(()));
    }
    is_allowed
}

fn commit(counted: CountedReset, result: Result<(), CommitError>) -> Result<(), CommitError> {
    let mut commit = std::pin::pin!(counted.commit(Box::pin(async move { result })));
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    match commit.as_mut().poll(&mut context) {
        std::task::Poll::Ready(result) => result,
        std::task::Poll::Pending => panic!("nothing to wait for"),
    }
}

fn until_allowed(times: usize, mut is_allowed: impl FnMut() -> bool) {
    assert!((0..times).all(|_| is_allowed()));
}

#[test]
fn a_network_has_half_of_what_a_user_has_in_a_day() {
    let (clock, limiter) = limiter();
    for (event, most) in [(ResetEvent::Email, 5), (ResetEvent::WrongCode, 10)] {
        let start = limiter.clock.elapsed();
        for home in [client("192.0.2.1"), client("2001:db8::1")] {
            until_allowed(most, || count(&limiter, home, 1, event));
            assert!(!count(&limiter, home, 1, event));
            // Another user, and another network.
            assert!(count(&limiter, home, 2, event));
        }
        assert!(count(&limiter, client("192.0.2.2"), 1, event));
        assert!(count(&limiter, client("2001:db8:0:1::1"), 1, event));
        // The same /64.
        assert!(!count(&limiter, client("2001:db8::ffff"), 1, event));

        clock.set(start + DAY - NANO);
        assert!(!count(&limiter, client("192.0.2.1"), 1, event));
        clock.set(start + DAY);
        until_allowed(most, || count(&limiter, client("192.0.2.1"), 1, event));
        assert!(!count(&limiter, client("192.0.2.1"), 1, event));
    }
}

#[test]
fn both_events_are_counted_apart() {
    let (_clock, limiter) = limiter();
    let home = client("192.0.2.1");
    until_allowed(5, || count(&limiter, home, 1, ResetEvent::Email));
    assert!(!count(&limiter, home, 1, ResetEvent::Email));
    until_allowed(10, || count(&limiter, home, 1, ResetEvent::WrongCode));
}

/// Only what is certainly not stored is taken back.
#[test]
fn an_event_counts_unless_nothing_was_stored() {
    let (_clock, limiter) = limiter();
    let home = client("192.0.2.1");
    for event in EVENTS {
        let begin = || limiter.count_reset(home, user(1), event);
        let counted = || limiter.resets(home, user(1), event);
        // Before the commit: cancelled, failed or panicked.
        let first = begin();
        assert_eq!(counted(), Some(1));
        drop(first);
        drop(begin().commit(Box::pin(std::future::pending())));
        assert_eq!(counted(), Some(0));
        assert_eq!(
            commit(begin(), Err(CommitError::RolledBack)),
            Err(CommitError::RolledBack)
        );
        assert_eq!(counted(), Some(0));

        assert_eq!(commit(begin(), Ok(())), Ok(()));
        assert_eq!(counted(), Some(1));
        let unknown = Err(CommitError::OutcomeUnknown);
        assert_eq!(commit(begin(), unknown), unknown);
        assert_eq!(counted(), Some(2));
        // Dropped while it was being committed.
        {
            let commit = begin().commit(Box::pin(std::future::pending()));
            let mut commit = std::pin::pin!(commit);
            let mut context = std::task::Context::from_waker(std::task::Waker::noop());
            assert!(commit.as_mut().poll(&mut context).is_pending());
        }
        assert_eq!(counted(), Some(3));
    }
}

/// Of either event and either version of IP, without any effect on the others.
#[test]
fn a_full_table_neither_refuses_nor_forgets_a_pair() {
    let (home, new) = (
        [client("192.0.2.1"), client("2001:db8::1")],
        [client("192.0.2.2"), client("2001:db8:0:1::1")],
    );
    for event in EVENTS {
        for version in 0..2 {
            let (clock, limiter) = small(3);
            let (home, other_version) = (home[version], home[1 - version]);
            until_refused(|| count(&limiter, home, 1, event));
            clock.advance(MINUTE);
            assert!(count(&limiter, home, 2, event) && count(&limiter, home, 3, event));
            // Full. The guilty pair stays, whatever comes.
            until_allowed(1_000, || count(&limiter, new[version], 4, event));
            assert_eq!(limiter.resets(new[version], user(4), event), None);
            assert!(!count(&limiter, home, 1, event));
            assert!(count(&limiter, home, 2, event));
            assert_eq!(limiter.resets(home, user(2), event), Some(2));
            // The other tables have room.
            assert!(count(&limiter, other_version, 4, event));
            assert_eq!(limiter.resets(other_version, user(4), event), Some(1));
            let other_event = EVENTS[usize::from(event == ResetEvent::Email)];
            assert!(count(&limiter, new[version], 4, other_event));
            assert_eq!(limiter.resets(new[version], user(4), other_event), Some(1));

            // A place is free exactly when the guilty pair leaves. Nothing from before counts.
            clock.set(DAY - NANO);
            assert!(count(&limiter, new[version], 4, event));
            assert_eq!(limiter.resets(new[version], user(4), event), None);
            assert!(!count(&limiter, home, 1, event));
            clock.set(DAY);
            assert!(count(&limiter, new[version], 4, event));
            assert_eq!(limiter.resets(new[version], user(4), event), Some(1));
            // Now without room itself, and free for as long.
            assert!(count(&limiter, home, 1, event));
        }
    }
}

/// With the approved size, and one event for each request that a network has in a day.
#[test]
fn one_network_cannot_fill_a_table() {
    let (_clock, limiter) = limiter();
    let attacker = client("192.0.2.1");
    for event in EVENTS {
        for id in 0..14_400 {
            assert!(count(&limiter, attacker, id, event));
        }
        assert!(count(&limiter, client("192.0.2.2"), 1, event));
        assert_eq!(limiter.resets(client("192.0.2.2"), user(1), event), Some(1));
    }
    // Many events of one pair are one entry.
    until_refused(|| count(&limiter, attacker, 1, ResetEvent::WrongCode));
    let tables = limiter.tables.lock().unwrap();
    assert_eq!(tables.v4.wrong_reset_codes.len(), 14_401);
    assert_eq!(tables.v6.wrong_reset_codes.len(), 0);
}

#[test]
fn parallel_resets_are_counted_exactly() {
    let (_clock, limiter) = limiter();
    let home = client("192.0.2.1");
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for _ in 0..500 {
                    let counted = limiter.count_reset(home, user(2), ResetEvent::Email);
                    assert!(commit(counted, Err(CommitError::RolledBack)).is_err());
                    count(&limiter, home, 3, ResetEvent::Email);
                }
            });
        }
    });
    assert_eq!(limiter.resets(home, user(2), ResetEvent::Email), Some(0));
    assert_eq!(limiter.resets(home, user(3), ResetEvent::Email), Some(5));
}
