//! Stands between the server and PostgreSQL, so that a test can take the database away
//! without disturbing the other tests. Also used by the tests of `infrastructure`.
#![allow(dead_code, reason = "each test program uses a part of this")]

use std::io::{Read as _, Write as _};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    Works,
    /// Every connection is closed, as if PostgreSQL had stopped.
    Closed,
    /// Connections stay open, but nothing arrives, as if the network had failed.
    Silent,
    /// The first COMMIT does not reach PostgreSQL; the line is closed instead.
    LosesCommit,
    /// PostgreSQL gets the first COMMIT and answers, but the line is closed before the
    /// answer arrives.
    LosesAnswer,
    /// The COMMIT is on its way to PostgreSQL.
    AwaitsAnswer,
}

/// How SQLx sends it: as a simple query.
const COMMIT: &[u8] = b"COMMIT\0";

pub struct Relay {
    pub port: String,
    line: Arc<Mutex<Line>>,
}

impl Relay {
    pub fn to(port: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let own = listener.local_addr().unwrap().port().to_string();
        let line = Arc::new(Mutex::new(Line::Works));
        let target = format!("127.0.0.1:{port}");
        let state = line.clone();
        thread::spawn(move || {
            for client in listener.incoming() {
                let client = client.unwrap();
                if *state.lock().unwrap() == Line::Closed {
                    continue;
                }
                let server = TcpStream::connect(&target).unwrap();
                pass_on(&client, &server, &state);
                pass_on(&server, &client, &state);
            }
        });
        Self { port: own, line }
    }

    pub fn line(&self) -> Line {
        *self.line.lock().unwrap()
    }

    pub fn set(&self, line: Line) {
        *self.line.lock().unwrap() = line;
    }
}

fn pass_on(from: &TcpStream, to: &TcpStream, state: &Arc<Mutex<Line>>) {
    let (mut from, mut to) = (from.try_clone().unwrap(), to.try_clone().unwrap());
    let state = state.clone();
    // Wakes up regularly to look at the state.
    from.set_read_timeout(Some(Duration::from_millis(50)))
        .unwrap();
    thread::spawn(move || {
        let mut buffer = [0; 4096];
        loop {
            let line = *state.lock().unwrap();
            match line {
                Line::Closed => break,
                Line::Silent => {
                    thread::sleep(Duration::from_millis(50));
                    continue;
                }
                _ => {}
            }
            let read = from.read(&mut buffer);
            // The line may have failed while this waited for something to arrive.
            while *state.lock().unwrap() == Line::Silent {
                thread::sleep(Duration::from_millis(50));
            }
            if let Ok(count) = read
                && !arrives(&buffer[..count], &mut state.lock().unwrap())
            {
                break;
            }
            match read {
                Ok(0) => break,
                Ok(count) if to.write_all(&buffer[..count]).is_ok() => {}
                Err(error) if is_timeout(error.kind()) => {}
                _ => break,
            }
        }
        // Fails only if the other direction was faster.
        let _closed = from.shutdown(Shutdown::Both);
        let _closed = to.shutdown(Shutdown::Both);
    });
}

/// Whether these bytes are passed on, after a change of the state that they cause.
fn arrives(bytes: &[u8], line: &mut Line) -> bool {
    let commit = bytes.windows(COMMIT.len()).any(|part| part == COMMIT);
    match *line {
        Line::LosesCommit if commit => *line = Line::Closed,
        Line::LosesAnswer if commit => *line = Line::AwaitsAnswer,
        // Only the answer can follow.
        Line::AwaitsAnswer if !bytes.is_empty() => *line = Line::Closed,
        _ => {}
    }
    *line != Line::Closed
}

fn is_timeout(error: std::io::ErrorKind) -> bool {
    use std::io::ErrorKind::{TimedOut, WouldBlock};
    matches!(error, TimedOut | WouldBlock)
}
