#![forbid(unsafe_code)]
//! SigmaOS-pacman-mirrors — mirror manager CLI.
//!
//! Commands (state at --file PATH or $XDG_DATA_HOME/sigmaos/mirrors.json):
//!   add <url> --country CC [--priority N]
//!   remove <url> | enable <url> | disable <url>
//!   list [--all] | rank [speed|priority] | best
//!   sync <url> [--timeout SECS]   real HTTP timing probe (curl)
//!   sync-all [--timeout SECS]     probe every enabled mirror
//!   clear

use sigmaos_pacman_mirrors::{Mirror, MirrorManager};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

fn state_path() -> PathBuf {
    std::env::var("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/share")
        })
        .join("sigmaos/mirrors.json")
}

fn load(path: &PathBuf) -> MirrorManager {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|_| MirrorManager::load_from(path).ok())
        .unwrap_or_default()
}

/// Measure real HTTP latency to a mirror URL via curl.
fn probe(url: &str, timeout: u64) -> Result<u64, String> {
    let start = Instant::now();
    let status = std::process::Command::new("curl")
        .args([
            "-o",
            "/dev/null",
            "-s",
            "-m",
            &timeout.to_string(),
            "-w",
            "%{http_code}",
            url,
        ])
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !status.status.success() {
        return Err(format!("curl exit {}", status.status));
    }
    let _code = String::from_utf8_lossy(&status.stdout);
    Ok(start.elapsed().as_millis() as u64)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut path = state_path();
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--file" && i + 1 < args.len() {
            path = PathBuf::from(&args[i + 1]);
            i += 2;
        } else {
            rest.push(args[i].clone());
            i += 1;
        }
    }
    if rest.is_empty() {
        eprintln!("usage: pacman-mirrors [--file PATH] add|remove|enable|disable|list|rank|best|sync|sync-all|clear ...");
        return ExitCode::from(2);
    }
    let fail = |e: String| {
        eprintln!("error: {e}");
        ExitCode::FAILURE
    };
    let mut mgr = load(&path);
    let persist = |m: &MirrorManager| -> Result<(), String> {
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        m.save_to(&path).map_err(|e| e.to_string())
    };
    let timeout = rest
        .iter()
        .position(|s| s == "--timeout")
        .and_then(|i| rest.get(i + 1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(10u64);
    let cmd = rest[0].as_str();
    let code = match cmd {
        "add" => {
            let Some(url) = rest.get(1) else {
                return ExitCode::from(2);
            };
            let mut country = "".to_string();
            let mut priority = 0;
            let mut j = 2;
            while j < rest.len() {
                match rest[j].as_str() {
                    "--country" => {
                        if let Some(c) = rest.get(j + 1) {
                            country = c.clone();
                        }
                        j += 2;
                    }
                    "--priority" => {
                        if let Some(p) = rest.get(j + 1).and_then(|s| s.parse().ok()) {
                            priority = p;
                        }
                        j += 2;
                    }
                    _ => j += 1,
                }
            }
            let m = Mirror::new(url, country).with_priority(priority);
            match mgr.add_mirror(m) {
                Ok(()) => match persist(&mgr) {
                    Ok(()) => {
                        println!("added {url}");
                        ExitCode::SUCCESS
                    }
                    Err(e) => fail(e),
                },
                Err(e) => fail(e.to_string()),
            }
        }
        "remove" => {
            let Some(url) = rest.get(1) else {
                return ExitCode::from(2);
            };
            match mgr.remove_mirror(url) {
                Ok(()) => match persist(&mgr) {
                    Ok(()) => {
                        println!("removed {url}");
                        ExitCode::SUCCESS
                    }
                    Err(e) => fail(e),
                },
                Err(e) => fail(e.to_string()),
            }
        }
        "enable" | "disable" => {
            let Some(url) = rest.get(1) else {
                return ExitCode::from(2);
            };
            match mgr.set_enabled(url, cmd == "enable") {
                Ok(()) => match persist(&mgr) {
                    Ok(()) => {
                        println!("{cmd} {url}");
                        ExitCode::SUCCESS
                    }
                    Err(e) => fail(e),
                },
                Err(e) => fail(e.to_string()),
            }
        }
        "list" => {
            let all = rest.iter().any(|s| s == "--all");
            let mirrors = if all {
                mgr.list_mirrors()
            } else {
                mgr.list_enabled()
            };
            let mut v: Vec<_> = mirrors.into_iter().collect();
            v.sort_by_key(|m| m.url.clone());
            for m in v {
                println!(
                    "{:<55} {:<4} pri={:<3} {}ms {}",
                    m.url,
                    m.country,
                    m.priority,
                    m.response_time_ms
                        .map(|t| t.to_string())
                        .unwrap_or_else(|| "-".into()),
                    if m.enabled { "on " } else { "off" }
                );
            }
            ExitCode::SUCCESS
        }
        "rank" => {
            let by = rest.get(1).map(String::as_str).unwrap_or("speed");
            let v = if by == "priority" {
                mgr.rank_by_priority()
            } else {
                mgr.rank_by_speed()
            };
            for (i, m) in v.iter().enumerate() {
                println!(
                    "{}. {:<55} {}ms",
                    i + 1,
                    m.url,
                    m.response_time_ms
                        .map(|t| t.to_string())
                        .unwrap_or_else(|| "-".into())
                );
            }
            ExitCode::SUCCESS
        }
        "best" => match mgr.best_mirror() {
            Some(m) => {
                println!(
                    "{} ({}ms)",
                    m.url,
                    m.response_time_ms
                        .map(|t| t.to_string())
                        .unwrap_or_else(|| "?".into())
                );
                ExitCode::SUCCESS
            }
            None => fail("no enabled mirrors".into()),
        },
        "sync" | "sync-all" => {
            let targets: Vec<String> = if cmd == "sync" {
                rest.get(1).cloned().into_iter().collect()
            } else {
                mgr.list_enabled().iter().map(|m| m.url.clone()).collect()
            };
            if targets.is_empty() {
                return fail("no mirrors to sync".into());
            }
            let mut ok = 0;
            for url in targets {
                match probe(&url, timeout) {
                    Ok(ms) => match mgr.record_response(&url, ms) {
                        Ok(()) => {
                            println!("{url}: {ms}ms");
                            ok += 1;
                        }
                        Err(e) => eprintln!("{url}: {e}"),
                    },
                    Err(e) => eprintln!("{url}: probe failed ({e})"),
                }
            }
            match persist(&mgr) {
                Ok(()) => {
                    println!("-- {ok} mirror(s) measured");
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            }
        }
        "clear" => {
            mgr = MirrorManager::new();
            match persist(&mgr) {
                Ok(()) => {
                    println!("cleared");
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            }
        }
        _ => {
            eprintln!("unknown command: {cmd}");
            ExitCode::from(2)
        }
    };
    code
}
