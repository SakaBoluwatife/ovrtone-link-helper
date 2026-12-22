//! Ovrtone Link helper: joins the Ableton Link session on the local network and shares it with
//! programs on this computer over TCP on 127.0.0.1 (never any other interface).
//!
//! The protocol is Carabiner's (Deep Symmetry), so a client written for either works with both:
//! one command per line, one reply per line, and an unsolicited `status` line on connect and
//! whenever the tempo, the number of peers or the transport changes. Times are microseconds on
//! Link's clock, the same base as `:start` in `status`.
//!
//! Extra commands, not in Carabiner: `enable-link` and `disable-link` (Link is on at start).
//!
//! One instance per port (the port is bound exclusively). Exits once no client has been
//! connected for `IDLE`.
//!
//! Copyright (C) 2026 Sabi Audio. Licensed under the GNU GPL, version 2 or (at your option)
//! any later version; see LICENSE.
#![cfg_attr(windows, windows_subsystem = "windows")]

use rusty_link::{AblLink, SessionState};
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const PORT: u16 = 17000;
/// The bar `status` reports `:start` and `:beat` against.
const QUANTUM: f64 = 4.0;
const IDLE: Duration = Duration::from_secs(30);
/// Status is sent at most this often.
const TICK: Duration = Duration::from_millis(20);

type Writer = Arc<Mutex<TcpStream>>;

struct Hub {
    link: AblLink,
    clients: Mutex<Vec<(u64, Writer)>>,
    /// When the last client left (or the helper started).
    alone_since: Mutex<Option<Instant>>,
}

fn main() {
    let port = std::env::args()
        .skip_while(|a| a != "--port")
        .nth(1)
        .and_then(|p| p.parse().ok())
        .unwrap_or(PORT);
    // A second instance cannot bind: it leaves at once.
    let Ok(listener) = TcpListener::bind((Ipv4Addr::LOCALHOST, port)) else {
        std::process::exit(1)
    };
    let link = AblLink::new(120.0);
    link.enable(true);
    let hub = Arc::new(Hub {
        link,
        clients: Mutex::new(Vec::new()),
        alone_since: Mutex::new(Some(Instant::now())),
    });
    let h = hub.clone();
    thread::spawn(move || watch(&h));
    for (id, stream) in listener.incoming().flatten().zip(1u64..).map(|(s, i)| (i, s)) {
        if !stream.peer_addr().is_ok_and(|a| a.ip().is_loopback()) {
            continue;
        }
        let h = hub.clone();
        thread::spawn(move || serve(&h, id, stream));
    }
}

/// Sends `status` on every change and exits once alone for `IDLE`.
fn watch(hub: &Hub) {
    let mut last = String::new();
    loop {
        thread::sleep(TICK);
        let key = {
            let mut s = SessionState::new();
            hub.link.capture_app_session_state(&mut s);
            let playing = hub.link.is_start_stop_sync_enabled().then(|| s.is_playing());
            format!("{} {:.6} {playing:?}", hub.link.num_peers(), s.tempo())
        };
        if key != last {
            last = key;
            let line = status(&hub.link);
            hub.clients
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|(_, w)| send(w, &line));
        }
        let alone = *hub.alone_since.lock().unwrap_or_else(|e| e.into_inner());
        if alone.is_some_and(|t| t.elapsed() > IDLE) {
            hub.link.enable(false);
            std::process::exit(0);
        }
    }
}

fn send(w: &Writer, line: &str) -> bool {
    let mut s = w.lock().unwrap_or_else(|e| e.into_inner());
    s.write_all(line.as_bytes()).and_then(|()| s.flush()).is_ok()
}

fn serve(hub: &Hub, id: u64, stream: TcpStream) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    let Ok(write) = stream.try_clone() else { return };
    let w: Writer = Arc::new(Mutex::new(write));
    {
        let mut clients = hub.clients.lock().unwrap_or_else(|e| e.into_inner());
        clients.push((id, w.clone()));
        *hub.alone_since.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    if send(&w, &status(&hub.link)) {
        for line in BufReader::new(stream).lines() {
            let Ok(line) = line else { break };
            let line = line.trim();
            if !line.is_empty() && !send(&w, &reply(&hub.link, line)) {
                break;
            }
        }
    }
    let mut clients = hub.clients.lock().unwrap_or_else(|e| e.into_inner());
    clients.retain(|(i, _)| *i != id);
    if clients.is_empty() {
        *hub.alone_since.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }
}

fn status(link: &AblLink) -> String {
    let mut s = SessionState::new();
    link.capture_app_session_state(&mut s);
    let now = link.clock_micros();
    let mut out = format!(
        "status {{ :peers {} :bpm {:.6} :start {} :beat {:.6}",
        link.num_peers(),
        s.tempo(),
        s.time_at_beat(0.0, QUANTUM),
        s.beat_at_time(now, QUANTUM)
    );
    if link.is_start_stop_sync_enabled() {
        out += &format!(" :playing {}", s.is_playing());
    }
    out + " }\n"
}

/// The answer to one command line.
fn reply(link: &AblLink, line: &str) -> String {
    let words: Vec<&str> = line.split_whitespace().collect();
    let arg = |i: usize| words.get(i).copied().unwrap_or("");
    let num = |i: usize| arg(i).parse::<f64>().ok().filter(|v| v.is_finite());
    let time = |i: usize| arg(i).parse::<i64>().ok();
    let quantum = |i: usize| num(i).filter(|q| *q > 0.0 && *q <= 1000.0);
    let mut s = SessionState::new();
    link.capture_app_session_state(&mut s);
    let commit = |s: &SessionState| {
        link.commit_app_session_state(s);
        status(link)
    };
    match arg(0) {
        "status" => status(link),
        "version" => format!("version \"{}\"\n", env!("CARGO_PKG_VERSION")),
        "bpm" => match num(1).filter(|b| (20.0..=999.0).contains(b)) {
            Some(bpm) => {
                s.set_tempo(bpm, link.clock_micros());
                commit(&s)
            }
            None => format!("bad-bpm {}\n", arg(1)),
        },
        cmd @ ("beat-at-time" | "phase-at-time") => match (time(1), quantum(2)) {
            (None, _) => format!("bad-time {}\n", arg(1)),
            (_, None) => format!("bad-quantum {}\n", arg(2)),
            (Some(t), Some(q)) => {
                let (name, v) = if cmd == "beat-at-time" {
                    ("beat", s.beat_at_time(t, q))
                } else {
                    ("phase", s.phase_at_time(t, q))
                };
                format!("{cmd} {{ :when {t} :quantum {q:.6} :{name} {v:.6} }}\n")
            }
        },
        "time-at-beat" => match (num(1), quantum(2)) {
            (None, _) => format!("bad-beat {}\n", arg(1)),
            (_, None) => format!("bad-quantum {}\n", arg(2)),
            (Some(b), Some(q)) => format!(
                "time-at-beat {{ :beat {b:.6} :quantum {q:.6} :when {} }}\n",
                s.time_at_beat(b, q)
            ),
        },
        cmd @ ("request-beat-at-time" | "force-beat-at-time") => {
            match (num(1), time(2), quantum(3)) {
                (None, _, _) => format!("bad-beat {}\n", arg(1)),
                (_, None, _) => format!("bad-time {}\n", arg(2)),
                (_, _, None) => format!("bad-quantum {}\n", arg(3)),
                (Some(b), Some(t), Some(q)) => {
                    if cmd == "request-beat-at-time" {
                        s.request_beat_at_time(b, t, q);
                    } else {
                        s.force_beat_at_time(b, t, q);
                    }
                    commit(&s)
                }
            }
        }
        cmd @ ("start-playing" | "stop-playing") => match time(1) {
            Some(t) => {
                s.set_is_playing(cmd == "start-playing", t);
                commit(&s)
            }
            None => format!("bad-time {}\n", arg(1)),
        },
        cmd @ ("enable-start-stop-sync" | "disable-start-stop-sync") => {
            link.enable_start_stop_sync(cmd.starts_with("enable"));
            status(link)
        }
        cmd @ ("enable-link" | "disable-link") => {
            link.enable(cmd.starts_with("enable"));
            status(link)
        }
        _ => format!("unsupported {line}\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_match_carabiner() {
        let link = AblLink::new(120.0);
        assert_eq!(reply(&link, "bpm 1000"), "bad-bpm 1000\n");
        assert_eq!(reply(&link, "phase-at-time x 4"), "bad-time x\n");
        assert!(reply(&link, "bpm 128").starts_with("status { :peers 0 :bpm 128.000000 :start "));
        assert!(reply(&link, "phase-at-time 0 4").starts_with("phase-at-time { :when 0 :quantum 4.000000 :phase "));
        assert_eq!(reply(&link, "dance"), "unsupported dance\n");
    }
}
