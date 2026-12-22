//! `pf-agent desk …`: the desk's programs on this computer (Linux). The farm starts them as
//! short-lived systemd units; they can be run by hand too.

use anyhow::Result;
use std::path::PathBuf;

#[derive(clap::Subcommand, Clone)]
pub enum Cmd {
    /// Take mouse and keyboard input from the farm's lane and press it here.
    Serve {
        #[arg(long, default_value = "0.0.0.0:51850")]
        bind: String,
        #[arg(long)]
        key_file: PathBuf,
    },
    /// Drive a row of computers with this computer's mouse and keyboard (Scroll Lock: next).
    Share {
        /// Left to right: "local" and "name@ip:port:WxH" for each other computer.
        #[arg(long)]
        row: String,
        #[arg(long)]
        key_file: PathBuf,
        /// Pointer speed (1 = as is).
        #[arg(long, default_value_t = 1.0)]
        speed: f64,
    },
    /// Serve a folder (read only) to the farm's computers for a while.
    Give {
        #[arg(long)]
        bind: String,
        #[arg(long)]
        root: PathBuf,
        #[arg(long)]
        key_file: PathBuf,
        #[arg(long, default_value_t = 600)]
        secs: u64,
    },
    /// Copy a file or folder from a computer that gives.
    Take {
        #[arg(long)]
        from: String,
        #[arg(long)]
        path: String,
        #[arg(long)]
        to: PathBuf,
        #[arg(long)]
        key_file: PathBuf,
        #[arg(long, default_value_t = 4)]
        parallel: usize,
    },
    /// This computer's screen size (WxH), or "none".
    Size,
    /// Send input to a computer that serves (text, a key combination or a click), for scripts and tests.
    Send {
        #[arg(long)]
        to: String,
        #[arg(long)]
        key_file: PathBuf,
        #[arg(long, default_value = "")]
        text: String,
        /// "ctrl+alt+t", "enter"...
        #[arg(long, default_value = "")]
        combo: String,
        /// Move the pointer to x,y (0..=65535 each) and click there.
        #[arg(long)]
        click: Option<String>,
    },
}

pub fn run(c: Cmd) -> Result<()> {
    let key = |p: &PathBuf| pf_desk::lane::read_key(p);
    match c {
        Cmd::Give { bind, root, key_file, secs } => pf_desk::files::give(&bind, &root, &key(&key_file)?, secs),
        Cmd::Take { from, path, to, key_file, parallel } => {
            let done = pf_desk::files::take(&from, &key(&key_file)?, &path, &to, parallel)?;
            println!("{}", serde_json::to_string(&done)?);
            Ok(())
        }
        Cmd::Send { to, key_file, text, combo, click } => {
            use pf_desk::lane::Event;
            let (mut events, skipped) = pf_desk::keys::type_text(&text);
            if !combo.is_empty() {
                events.extend(pf_desk::keys::combo(&combo).ok_or_else(|| anyhow::anyhow!("unknown key in {combo}"))?);
            }
            if let Some(c) = click {
                let (x, y) = c.split_once(',').ok_or_else(|| anyhow::anyhow!("--click x,y"))?;
                events.push(Event::Abs { x: x.trim().parse()?, y: y.trim().parse()? });
                events.push(Event::Button { code: pf_desk::keys::BTN_LEFT, down: true });
                events.push(Event::Button { code: pf_desk::keys::BTN_LEFT, down: false });
            }
            let mut tx = pf_desk::lane::Sender::new(&key(&key_file)?);
            let sock = std::net::UdpSocket::bind("0.0.0.0:0")?;
            // Each packet three times: the receiver drops the copies.
            for p in tx.seal_all(&events) {
                for _ in 0..3 {
                    sock.send_to(&p, &to)?;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            println!("{} events sent, {skipped} characters left out", events.len());
            Ok(())
        }
        Cmd::Size => {
            match pf_desk::layout::local_size() {
                Some((w, h)) => println!("{w}x{h}"),
                None => println!("none"),
            }
            Ok(())
        }
        #[cfg(target_os = "linux")]
        Cmd::Serve { bind, key_file } => pf_desk::run::serve(&bind, &key(&key_file)?),
        #[cfg(target_os = "linux")]
        Cmd::Share { row, key_file, speed } => {
            let local = pf_desk::layout::local_size().unwrap_or((1920, 1080));
            pf_desk::run::share(pf_desk::layout::parse_row(&row, local)?, &key(&key_file)?, speed)
        }
        #[cfg(not(target_os = "linux"))]
        Cmd::Serve { .. } | Cmd::Share { .. } => anyhow::bail!("the desk's mouse and keyboard work on Linux computers for now"),
    }
}
