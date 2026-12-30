//! Runs the real program. Nothing waits forever, and no program outlives its test.
#![allow(dead_code, reason = "each test file uses a part of this")]

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

pub const PROVIDERS: [&str; 5] = [
    "INSTRUMENT_PROVIDER",
    "HISTORICAL_DATA_PROVIDER",
    "LIVE_MARKET_DATA_PROVIDER",
    "EXECUTION_PROVIDER",
    "ACCOUNT_PROVIDER",
];
pub const OTHERS: [&str; 5] = [
    "MARKET_DATA_MODE",
    "HTTP_BIND_ADDR",
    "LOG_LEVEL",
    "LOG_FORMAT",
    "EMAIL_SENDER",
];
pub const KEYS: [&str; 3] = [
    "ACCESS_TOKEN_SIGNING_KEY",
    "ACCESS_TOKEN_EXTRA_PUBLIC_KEYS",
    "EMAIL_CODE_HMAC_KEY",
];

/// Without a default, or with a value that is only valid for one database.
const DATABASE: [&str; 6] = [
    "DATABASE_PORT",
    "DATABASE_NAME",
    "DATABASE_PASSWORD",
    "MIGRATION_DATABASE_PASSWORD",
    "DATABASE_URL",
    "PGOPTIONS",
];

/// 32 bytes that everybody can see here. For tests only.
pub const SIGNING_KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";

/// Another one, for the hashes of codes.
pub const CODE_KEY: &str = "AQECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";

/// As a value: the setting is not there at all.
pub const NOT_SET: &str = "(not set)";

const PATIENCE: Duration = Duration::from_secs(20);

const SERVER: &str = env!("CARGO_BIN_EXE_server");

/// The program with exactly these settings, on a free port unless they say otherwise.
pub struct Running {
    program: Child,
    stdout: Receiver<String>,
    stderr: Receiver<String>,
    seen: String,
    address: Option<SocketAddr>,
}

/// Passes on every line, so that the test can wait for one with a time limit.
fn lines(output: impl std::io::Read + Send + 'static) -> Receiver<String> {
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    receive
}

/// Everything until the program closes the output.
fn rest(output: &Receiver<String>) -> String {
    let mut text = String::new();
    loop {
        match output.recv_timeout(PATIENCE) {
            Ok(line) => text = text + &line + "\n",
            Err(mpsc::RecvTimeoutError::Disconnected) => return text,
            Err(mpsc::RecvTimeoutError::Timeout) => panic!("the output stays open: {text}"),
        }
    }
}

impl Running {
    fn launch(program: &str, settings: &[(&str, &str)]) -> Self {
        let mut server = Command::new(program);
        for name in PROVIDERS
            .iter()
            .chain(&OTHERS)
            .chain(&KEYS)
            .chain(&DATABASE)
        {
            server.env_remove(name);
        }
        server.env("HTTP_BIND_ADDR", "127.0.0.1:0");
        // Enough to be valid. Tests with a database pass the real ones.
        server.env("DATABASE_PASSWORD", "test-value");
        server.env("ACCESS_TOKEN_SIGNING_KEY", SIGNING_KEY);
        server.env("EMAIL_CODE_HMAC_KEY", CODE_KEY);
        for (name, value) in settings {
            match *value {
                NOT_SET => server.env_remove(name),
                value => server.env(name, value),
            };
        }
        server.stdin(Stdio::null());
        server.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut program = server.spawn().unwrap();
        Self {
            stdout: lines(program.stdout.take().unwrap()),
            stderr: lines(program.stderr.take().unwrap()),
            program,
            seen: String::new(),
            address: None,
        }
    }

    /// Returns once the program accepts connections, which it must do.
    pub fn start(settings: &[(&str, &str)]) -> Self {
        Self::server(settings).listening()
    }

    pub fn server(settings: &[(&str, &str)]) -> Self {
        Self::launch(SERVER, settings)
    }

    /// Waits until the program accepts connections.
    pub fn listening(mut self) -> Self {
        let running = &mut self;
        let line = running.wait_for("listening");
        let address = line.split("127.0.0.1:").nth(1).unwrap();
        let port: String = address.chars().take_while(char::is_ascii_digit).collect();
        running.address = Some(([127, 0, 0, 1], port.parse().unwrap()).into());
        self
    }

    /// The next line of standard output with this text.
    pub fn wait_for(&mut self, text: &str) -> String {
        loop {
            let Ok(line) = self.stdout.recv_timeout(PATIENCE) else {
                let seen = &self.seen;
                panic!("{text:?} is missing in: {seen}");
            };
            self.seen = format!("{}{line}\n", self.seen);
            if line.contains(text) {
                return line;
            }
        }
    }

    /// Sends a request and returns the complete reply.
    pub fn send(&self, first: &str, headers: &str) -> String {
        send(self.address(), first, headers, "")
    }

    /// For requests from other threads.
    pub fn address(&self) -> SocketAddr {
        self.address.unwrap()
    }

    pub fn id(&self) -> u32 {
        self.program.id()
    }

    /// Waits until the program ends by itself. Returns exit code, output and errors.
    pub fn wait(mut self) -> (Option<i32>, String, String) {
        let deadline = Instant::now() + PATIENCE;
        let status = loop {
            if let Some(status) = self.program.try_wait().unwrap() {
                break status;
            }
            assert!(Instant::now() < deadline, "the program does not end");
            thread::sleep(Duration::from_millis(10));
        };
        let stdout = self.seen.clone() + &rest(&self.stdout);
        (status.code(), stdout, rest(&self.stderr))
    }

    /// Ends the program and returns its output. It must not have reported an error.
    pub fn kill(mut self) -> String {
        assert_eq!(self.program.try_wait().unwrap(), None, "ended by itself");
        self.program.kill().unwrap();
        let (_, stdout, stderr) = self.wait();
        assert_eq!(stderr, "");
        stdout
    }
}

/// Sends a request and returns the complete reply.
pub fn send(server: SocketAddr, first: &str, headers: &str, body: &str) -> String {
    let mut stream = TcpStream::connect(server).unwrap();
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    let request =
        format!("{first} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n{headers}\r\n{body}");
    stream.write_all(request.as_bytes()).unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    reply
}

impl Drop for Running {
    fn drop(&mut self) {
        // Fails only if the program has already ended.
        let _ended = self.program.kill();
        let _status = self.program.wait();
    }
}

/// Runs the program with settings that must stop it.
pub fn start(settings: &[(&str, &str)]) -> (Option<i32>, String, String) {
    Running::launch(SERVER, settings).wait()
}

/// Runs the migration command.
pub fn migrate(settings: &[(&str, &str)]) -> (Option<i32>, String, String) {
    Running::launch(env!("CARGO_BIN_EXE_migrate"), settings).wait()
}

/// Expects a refusal, reported only as an error, and returns the message.
pub fn refusal(settings: &[(&str, &str)]) -> String {
    let (code, stdout, stderr) = start(settings);
    assert_eq!(code, Some(1), "{settings:?}: {stdout}{stderr}");
    assert_eq!(stdout, "", "{settings:?}");
    assert!(stderr.starts_with("Bullion cannot start: "), "{stderr}");
    stderr.replace("\r\n", "\n")
}
