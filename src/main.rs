//! claudarium: a living terminal around the real Claude Code.
// Drawing calls take positions, sizes and colours; grouping them in structs would only add noise.
#![allow(clippy::too_many_arguments, clippy::large_enum_variant)]
mod app;
mod brain;
mod canvas;
mod ext;
mod git;
mod layout;
mod mascot;
mod procs;
mod model;
mod proto;
mod server;
mod term;

use anyhow::{Context, Result};
use proto::ToServer;
use std::{io::Read, os::unix::net::UnixStream, path::PathBuf, time::Duration};

const HELP: &str = "claudarium: a living terminal around the real Claude Code (unofficial)

  claudarium [DIR] [-- CLAUDE ARGS]   open DIR; joins its session if one is running
  claudarium --layout NAME [DIR]      development, agents, git, brain, focus, ambient, overnight
  claudarium --panel NAME [DIR]       one panel of the same session, e.g. for a second monitor
  claudarium status                   list running sessions
  claudarium stop [DIR]               end the session of DIR
  claudarium --version
";

/// Called by Claude Code for every hook. Must be quick, silent and harmless when the app is gone.
fn forward(status: bool) {
    let mut s = String::new();
    if std::io::stdin().take(8 << 20).read_to_string(&mut s).is_err() { return }
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) else { return };
    if status {
        println!("{}", v["model"]["display_name"].as_str().unwrap_or_default());
    }
    let Some(mut c) = std::env::var_os("CLAUDARIUM_SOCK").and_then(|p| UnixStream::connect(p).ok()) else { return };
    let _ = c.set_write_timeout(Some(Duration::from_millis(500)));
    let _ = server::send(&mut c, &if status { ToServer::Status(v) } else { ToServer::Hook(v) });
}

fn main() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let extra = args.iter().position(|a| a == "--").map(|i| { let e = args.split_off(i + 1); args.pop(); e }).unwrap_or_default();
    let mut opt = |name: &str| args.iter().position(|a| a == name).filter(|i| i + 1 < args.len()).map(|i| { args.remove(i); args.remove(i) });
    let panel = opt("--panel").map(|p| layout::Kind::parse(&p).with_context(|| format!("no such panel: {p}"))).transpose()?;
    let start = opt("--layout").map(|p| layout::preset(&p).with_context(|| format!("no such layout: {p}"))).transpose()?;
    let dir = |i: usize| -> Result<PathBuf> {
        let p = args.get(i).map_or(".", |s| s.as_str());
        std::fs::canonicalize(p).with_context(|| format!("no such directory: {p}"))
    };
    match args.first().map(String::as_str) {
        Some("hook") => forward(false),
        Some("statusline") => forward(true),
        Some("serve") => server::serve(&dir(1)?, None, extra)?,
        Some("serve-program") => server::serve(&dir(1)?, Some(extra), vec![])?,
        Some("status") => {
            for e in std::fs::read_dir(server::run_dir()?)?.flatten() {
                let up = UnixStream::connect(e.path()).is_ok();
                if up { println!("running  {}", e.file_name().to_string_lossy().trim_end_matches(".sock")) } else { let _ = std::fs::remove_file(e.path()); } // left by a killed session
            }
        }
        Some("stop") => {
            let mut c = UnixStream::connect(server::socket_for(&dir(1)?)?).context("no running session for this directory")?;
            server::send(&mut c, &ToServer::Stop)?;
        }
        Some("-h" | "--help" | "help") => print!("{HELP}"),
        Some("-V" | "--version") => println!("claudarium {}", env!("CARGO_PKG_VERSION")),
        _ => {
            let cwd = dir(0)?;
            let sock = server::ensure(&cwd, &extra)?;
            app::run(cwd, &sock, panel, start)?;
        }
    }
    Ok(())
}
