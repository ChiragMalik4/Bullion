//! The connections of the HTTP server, from the first to a clean end.
//!
//! `axum::serve` would be shorter, but it waits forever for a client that never finishes its
//! headers, and it has no time limit for stopping.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use api::PeerAddress;
use axum::Router;
use axum::http::Request;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::{Service as _, service_fn};
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::server::graceful::GracefulShutdown;
use hyper_util::service::TowerToHyperService;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::sleep;
use tracing::{debug, info, warn};

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// For the complete headers of a request, and for a connection that sends nothing.
    pub headers: Duration,
    /// For the requests that still run when the server stops.
    pub shutdown: Duration,
}

pub const LIMITS: Limits = Limits {
    headers: Duration::from_secs(10),
    // Docker ends a container ten seconds after asking it to stop.
    shutdown: Duration::from_secs(8),
};

/// How the server ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped {
    Cleanly,
    /// Requests were still running and got no response, or tasks in the background were not
    /// finished.
    CutOff,
}

/// Serves until `signals` counts the first request to stop, then calls `not_ready`, accepts
/// nothing new and lets the running requests and the `background` finish. That is polled only
/// then, so it can also refuse new tasks. The time limit or a second request to stop ends
/// whatever is left.
pub async fn serve(
    listener: TcpListener,
    app: Router,
    limits: Limits,
    mut signals: watch::Receiver<u32>,
    not_ready: impl FnOnce(),
    background: impl Future<Output = ()>,
) -> Stopped {
    let mut http = http1::Builder::new();
    http.timer(TokioTimer::new())
        .header_read_timeout(limits.headers);
    let running = Running::default();
    let graceful = GracefulShutdown::new();
    let mut connections = JoinSet::new();
    loop {
        let (stream, peer) = tokio::select! {
            _ = signals.wait_for(|count| *count > 0) => break,
            // Forgets the connections that ended.
            Some(_) = connections.join_next() => continue,
            accepted = accept(&listener) => accepted,
        };
        let app = TowerToHyperService::new(app.clone());
        let running = running.clone();
        let counted = service_fn(move |mut request: Request<Incoming>| {
            let one = running.one();
            // Of the connection, never of a header, which the client writes (OQ-106).
            request.extensions_mut().insert(peer);
            let response = app.call(request);
            async move {
                let _one = one;
                response.await
            }
        });
        let connection = http.serve_connection(TokioIo::new(stream), counted);
        let connection = graceful.watch(connection);
        connections.spawn(async move {
            // The client was too slow, left, or did not send HTTP.
            if let Err(error) = connection.await {
                debug!(reason = %error, "connection failed");
            }
        });
    }

    not_ready();
    drop(listener);
    info!(running = running.count(), "stopping");
    let mut is_background_done = false;
    let background = async {
        background.await;
        is_background_done = true;
    };
    tokio::select! {
        // The background first: a request that ends now must not leave a new task behind.
        ((), ()) = async { tokio::join!(biased; background, graceful.shutdown()) } => {}
        () = sleep(limits.shutdown) => {}
        _ = signals.wait_for(|count| *count > 1) => {}
    }
    // A connection without a request, such as one with unfinished headers, loses nothing.
    let cut_off = running.count();
    connections.shutdown().await;
    if cut_off > 0 {
        warn!(cut_off, "stopped before every request was finished");
        return Stopped::CutOff;
    }
    if !is_background_done {
        return Stopped::CutOff;
    }
    info!("stopped");
    Stopped::Cleanly
}

/// The next connection. Never gives up: an error concerns either one client or a temporary
/// shortage, for example of file handles.
async fn accept(listener: &TcpListener) -> (TcpStream, PeerAddress) {
    loop {
        match listener.accept().await {
            Ok((stream, address)) => return (stream, PeerAddress::new(address.ip())),
            Err(error) if is_about_one_client(error.kind()) => {}
            Err(error) => {
                warn!(reason = %error.kind(), "cannot accept connections");
                sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

const fn is_about_one_client(error: io::ErrorKind) -> bool {
    matches!(
        error,
        io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionReset
    )
}

/// The number of requests without a response.
#[derive(Clone, Default)]
struct Running(Arc<AtomicUsize>);

struct One(Arc<AtomicUsize>);

impl Running {
    fn one(&self) -> One {
        self.0.fetch_add(1, Ordering::AcqRel);
        One(self.0.clone())
    }

    fn count(&self) -> usize {
        self.0.load(Ordering::Acquire)
    }
}

impl Drop for One {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::sync::atomic::AtomicBool;

    use axum::Extension;
    use axum::routing::get;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpSocket;
    use tokio::sync::{Barrier, Notify};
    use tokio::task::JoinHandle;
    use tokio::time::{Instant, timeout};

    use super::*;

    /// Short enough for a quick test, long enough for a busy computer.
    const SHORT: Duration = Duration::from_millis(500);
    /// Never reached in a test that passes.
    const LONG: Duration = Duration::from_secs(60);
    const PATIENCE: Duration = Duration::from_secs(15);
    const GET: &str = "GET / HTTP/1.1\r\nHost: test\r\n\r\n";

    /// A running server. It belongs to the runtime of its test and ends with it.
    struct Program {
        address: SocketAddr,
        stop: watch::Sender<u32>,
        is_not_ready: Arc<AtomicBool>,
        ended: JoinHandle<Stopped>,
    }

    impl Program {
        async fn start(headers: Duration, shutdown: Duration, app: Router) -> Self {
            Self::start_with(headers, shutdown, app, async {}).await
        }

        async fn start_with(
            headers: Duration,
            shutdown: Duration,
            app: Router,
            background: impl Future<Output = ()> + Send + 'static,
        ) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let (stop, signals) = watch::channel(0);
            let is_not_ready = Arc::new(AtomicBool::new(false));
            let flag = is_not_ready.clone();
            let limits = Limits { headers, shutdown };
            let ended = tokio::spawn(async move {
                let not_ready = move || flag.store(true, Ordering::Release);
                serve(listener, app, limits, signals, not_ready, background).await
            });
            Self {
                address,
                stop,
                is_not_ready,
                ended,
            }
        }

        async fn send(&self, text: &str) -> TcpStream {
            let mut stream = TcpStream::connect(self.address).await.unwrap();
            stream.write_all(text.as_bytes()).await.unwrap();
            stream
        }

        async fn is_working(&self) -> bool {
            let request = "GET / HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n";
            is_success(&rest(self.send(request).await).await)
        }

        fn stop(&self) {
            self.stop.send_modify(|count| *count += 1);
        }

        async fn end(self) -> Stopped {
            let ended = timeout(PATIENCE, self.ended).await;
            ended.expect("the server does not stop").unwrap()
        }
    }

    /// Everything the server still sends before it closes the connection. A reset counts as
    /// closed.
    async fn rest(mut stream: TcpStream) -> String {
        let mut bytes = Vec::new();
        let read = timeout(PATIENCE, stream.read_to_end(&mut bytes)).await;
        let _closed = read.expect("the connection stays open");
        String::from_utf8(bytes).unwrap()
    }

    /// Exactly one response, of a connection that stays open.
    async fn response(stream: &mut TcpStream) -> String {
        let mut text = String::new();
        let read = async {
            while !text.ends_with("done") {
                let byte = stream.read_u8().await.unwrap();
                text.push(char::from(byte));
            }
        };
        timeout(PATIENCE, read).await.expect("no response");
        text
    }

    fn is_success(reply: &str) -> bool {
        reply.starts_with("HTTP/1.1 200 OK\r\n") && reply.ends_with("\r\n\r\ndone")
    }

    fn quick() -> Router {
        Router::new().route("/", get(async || "done"))
    }

    /// Answers when `finish` is notified, and tells `started` that it began.
    fn waiting(started: &Arc<Notify>, finish: &Arc<Notify>) -> Router {
        let (started, finish) = (started.clone(), finish.clone());
        let handler = async move || {
            started.notify_one();
            finish.notified().await;
            "done"
        };
        quick().route("/wait", get(handler))
    }

    const WAIT: &str = "GET /wait HTTP/1.1\r\nHost: test\r\n\r\n";

    async fn within<T>(work: impl Future<Output = T>) -> T {
        timeout(PATIENCE, work).await.expect("nothing happened")
    }

    /// Also if the client claims to be somebody else. macOS has only the first address of this
    /// computer.
    #[tokio::test]
    #[cfg_attr(target_os = "macos", ignore = "needs 127.0.0.2")]
    async fn every_request_has_the_address_of_its_connection() {
        let handler = async |Extension(peer): Extension<PeerAddress>| format!("{peer:?} done");
        let server = Program::start(SHORT, LONG, Router::new().route("/", get(handler))).await;
        for address in ["127.0.0.1", "127.0.0.2"] {
            let socket = TcpSocket::new_v4().unwrap();
            let source = SocketAddr::new(address.parse().unwrap(), 0);
            socket.bind(source).unwrap();
            let mut stream = socket.connect(server.address).await.unwrap();
            let expected = format!("{:?}", PeerAddress::new(source.ip()));
            // Two requests of one connection.
            for _ in 0..2 {
                let claims = "GET / HTTP/1.1\r\nHost: test\r\nX-Forwarded-For: 192.0.2.1\r\n\r\n";
                stream.write_all(claims.as_bytes()).await.unwrap();
                let reply = response(&mut stream).await;
                assert!(reply.contains(&expected), "{reply}");
            }
        }
    }

    #[test]
    fn the_limits_are_the_approved_ones() {
        assert_eq!(LIMITS.headers, Duration::from_secs(10));
        assert_eq!(LIMITS.shutdown, Duration::from_secs(8));
    }

    #[tokio::test]
    async fn unfinished_headers_end_in_a_closed_connection() {
        let server = Program::start(SHORT, LONG, quick()).await;
        for unfinished in ["", "GET / HT", "GET / HTTP/1.1\r\nHost: test\r\n"] {
            let started = Instant::now();
            let stream = server.send(unfinished).await;
            assert!(server.is_working().await, "one client blocks the others");
            assert_eq!(rest(stream).await, "", "{unfinished:?}");
            assert!(started.elapsed() >= SHORT, "{unfinished:?}: too early");
        }
    }

    /// Sending a little now and then does not extend the limit.
    #[tokio::test]
    async fn slow_headers_do_not_extend_their_limit() {
        let server = Program::start(SHORT, LONG, quick()).await;
        let (mut from, mut to) = server.send("GET / HTTP/1.1\r\nX: ").await.into_split();
        let drip = async {
            while to.write_all(b"x").await.is_ok() {
                sleep(SHORT / 10).await;
            }
        };
        let closed = async {
            let mut bytes = Vec::new();
            let _closed = from.read_to_end(&mut bytes).await;
            assert!(bytes.is_empty());
        };
        within(async {
            tokio::select! {
                () = drip => {}
                () = closed => {}
            }
        })
        .await;
    }

    #[tokio::test]
    async fn a_connection_serves_several_requests_until_it_is_idle_too_long() {
        let server = Program::start(SHORT, LONG, quick()).await;
        let mut stream = server.send(GET).await;
        assert!(is_success(&response(&mut stream).await));
        stream.write_all(GET.as_bytes()).await.unwrap();
        assert!(is_success(&response(&mut stream).await));
        assert_eq!(rest(stream).await, "");
    }

    #[tokio::test]
    async fn the_header_limit_does_not_cut_off_a_slow_handler() {
        let slow = async || {
            sleep(SHORT * 3).await;
            "done"
        };
        let app = Router::new().route("/", get(slow));
        let server = Program::start(SHORT, LONG, app).await;
        assert!(server.is_working().await);
    }

    /// Every handler waits for all the others, so one after another would never end.
    #[tokio::test]
    async fn connections_are_served_at_the_same_time() {
        const CLIENTS: usize = 100;
        let all = Arc::new(Barrier::new(CLIENTS));
        let handler = async move || {
            all.wait().await;
            "done"
        };
        let app = Router::new().route("/", get(handler));
        let server = Program::start(LONG, LONG, app).await;
        let mut streams = Vec::new();
        for _ in 0..CLIENTS {
            streams.push(server.send(GET).await);
        }
        for mut stream in streams {
            assert!(is_success(&response(&mut stream).await));
        }
    }

    #[tokio::test]
    async fn a_client_that_leaves_ends_its_request_only() {
        struct Dropped(Arc<Notify>);
        impl Drop for Dropped {
            fn drop(&mut self) {
                self.0.notify_one();
            }
        }
        let (started, dropped) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        let (begin, end) = (started.clone(), dropped.clone());
        let handler = async move || {
            let _dropped = Dropped(end.clone());
            begin.notify_one();
            std::future::pending::<()>().await;
        };
        let app = quick().route("/wait", get(handler));
        let server = Program::start(LONG, LONG, app).await;
        let stream = server.send(WAIT).await;
        within(started.notified()).await;
        drop(stream);
        within(dropped.notified()).await;
        assert!(server.is_working().await);
        server.stop();
        assert_eq!(server.end().await, Stopped::Cleanly);
    }

    /// It shares the time of the requests, and ends with a second request to stop.
    #[tokio::test]
    async fn the_background_finishes_before_the_server_ends() {
        let finish = Arc::new(Notify::new());
        let done = finish.clone();
        let background = async move { done.notified().await };
        let server = Program::start_with(LONG, LONG, quick(), background).await;
        assert!(server.is_working().await);
        server.stop();
        sleep(SHORT / 5).await;
        assert!(!server.ended.is_finished(), "it did not wait");
        finish.notify_one();
        assert_eq!(server.end().await, Stopped::Cleanly);

        let forever = std::future::pending;
        let server = Program::start_with(LONG, SHORT, quick(), forever()).await;
        server.stop();
        assert_eq!(server.end().await, Stopped::CutOff);

        let server = Program::start_with(LONG, LONG, quick(), forever()).await;
        server.stop();
        sleep(SHORT / 5).await;
        server.stop();
        assert_eq!(server.end().await, Stopped::CutOff);
    }

    /// As the OpenAPI document says: no body, no content type and no request ID.
    fn assert_is_bare(reply: &str) {
        assert!(reply.ends_with("\r\n\r\n"), "no body expected: {reply}");
        let head = reply.to_ascii_lowercase();
        assert!(!head.contains("content-type:"), "{reply}");
        assert!(!head.contains("x-request-id:"), "{reply}");
    }

    #[tokio::test]
    async fn something_else_than_http_is_refused() {
        let server = Program::start(LONG, LONG, quick()).await;
        for wrong in ["not http\r\n\r\n", "\u{16}\u{3}\u{1}\r\n\r\n"] {
            let reply = rest(server.send(wrong).await).await;
            assert!(reply.starts_with("HTTP/1.1 400 Bad Request\r\n"), "{reply}");
            assert_is_bare(&reply);
        }
        let many = "X: x\r\n".repeat(200);
        let request = format!("GET / HTTP/1.1\r\nHost: test\r\n{many}\r\n");
        let reply = rest(server.send(&request).await).await;
        assert!(reply.starts_with("HTTP/1.1 431 "), "{reply}");
        assert_is_bare(&reply);
        let long = "a".repeat(70_000);
        let request = format!("GET /{long} HTTP/1.1\r\nHost: test\r\n\r\n");
        let reply = rest(server.send(&request).await).await;
        assert!(reply.starts_with("HTTP/1.1 414 "), "{reply}");
        assert_is_bare(&reply);
        assert!(server.is_working().await);
    }

    #[tokio::test]
    async fn stopping_lets_a_running_request_finish() {
        let (started, finish) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        let server = Program::start(LONG, LONG, waiting(&started, &finish)).await;
        let stream = server.send(WAIT).await;
        within(started.notified()).await;
        assert!(!server.is_not_ready.load(Ordering::Acquire));
        server.stop();
        within(async {
            while !server.is_not_ready.load(Ordering::Acquire) {
                sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
        // One attempt only: many would fill the queue of a listener that is still open, and
        // that looks like a refusal.
        sleep(Duration::from_millis(100)).await;
        let another = within(TcpStream::connect(server.address)).await;
        assert!(another.is_err(), "accepts new connections while stopping");
        assert!(!server.ended.is_finished(), "did not wait for the request");
        finish.notify_one();
        assert!(is_success(&rest(stream).await));
        assert_eq!(server.end().await, Stopped::Cleanly);
    }

    #[tokio::test]
    async fn a_request_that_never_finishes_is_cut_off_at_the_limit() {
        let (started, finish) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        let server = Program::start(LONG, SHORT, waiting(&started, &finish)).await;
        let stream = server.send(WAIT).await;
        within(started.notified()).await;
        let stopped = Instant::now();
        server.stop();
        assert_eq!(server.end().await, Stopped::CutOff);
        assert!(stopped.elapsed() >= SHORT, "too early");
        assert_eq!(rest(stream).await, "");
    }

    #[tokio::test]
    async fn a_second_request_to_stop_does_not_wait() {
        let (started, finish) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        let server = Program::start(LONG, LONG, waiting(&started, &finish)).await;
        let _stream = server.send(WAIT).await;
        within(started.notified()).await;
        server.stop();
        server.stop();
        assert_eq!(server.end().await, Stopped::CutOff);
    }

    /// None of them has a request that could be cut off.
    #[tokio::test]
    async fn open_connections_without_a_request_do_not_spoil_a_clean_stop() {
        let server = Program::start(LONG, LONG, quick()).await;
        let mut used = server.send(GET).await;
        response(&mut used).await;
        let _unused = server.send("").await;
        // Served after them, so both are accepted by now.
        assert!(server.is_working().await);
        server.stop();
        assert_eq!(server.end().await, Stopped::Cleanly);

        let server = Program::start(LONG, SHORT, quick()).await;
        let _unfinished = server.send("GET / HT").await;
        assert!(server.is_working().await);
        server.stop();
        assert_eq!(server.end().await, Stopped::Cleanly);
    }
}
