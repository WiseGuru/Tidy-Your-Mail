//! Runs a model file on this computer, with the server from llama.cpp that comes
//! with the app. It listens only on this computer, with a key made for this one
//! run, and only while mail is being read.
//!
//! A server left behind would hold several gigabytes. So it is started through a
//! second copy of this program, the guard, which stops it when this one ends for
//! any reason: the guard's input closes then, even after a crash. On Linux the
//! server also ends if the guard itself is killed, which looks like the app in a
//! list of running programs.

use super::client::Client;
use reqwest::Url;
use std::ffi::{OsStr, OsString};
use std::io::{self, Read};
use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const GUARD: &str = "--guard-engine";
/// Fits the longest question there is, in any language, and its answer.
const CONTEXT: &str = "12288";
/// Reading a large file from a slow disk takes minutes.
const LOADING: Duration = Duration::from_secs(300);
const STOPPING: Duration = Duration::from_secs(5);
const LOOK: Duration = Duration::from_millis(200);
const CANCELLED: &str = "Stopped.";

/// The name of the program inside the app's `engine` folder.
pub const PROGRAM: &str = if cfg!(windows) { "llama-server.exe" } else { "llama-server" };

pub struct Engine {
    base: Url,
    key: String,
    guard: Child,
    /// The guard stops the server when this closes.
    line: Option<ChildStdin>,
}

/// Call this first in `main` of any program that uses `Engine`.
pub fn guard_if_asked() {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() == Some(OsStr::new(GUARD)) {
        std::process::exit(guard(args).unwrap_or(1));
    }
}

fn guard(mut args: impl Iterator<Item = OsString>) -> io::Result<i32> {
    let program = args.next().ok_or(io::ErrorKind::InvalidInput)?;
    let mut server = server(&program).args(args).spawn()?;
    let (closed, line) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = io::stdin().read_to_end(&mut Vec::new());
        let _ = closed.send(());
    });
    loop {
        if line.recv_timeout(LOOK) != Err(mpsc::RecvTimeoutError::Timeout) {
            server.kill()?;
            server.wait()?;
            return Ok(0);
        }
        if let Some(status) = server.try_wait()? {
            return Ok(status.code().unwrap_or(1));
        }
    }
}

/// The server as the guard starts it.
fn server(program: &OsStr) -> Command {
    let mut command = quiet(program);
    command.stdin(Stdio::null());
    #[cfg(target_os = "linux")]
    // SAFETY: runs between fork and exec, where only async-signal-safe calls are
    // allowed. `prctl` is a plain system call, and reading `errno` allocates nothing.
    unsafe {
        std::os::unix::process::CommandExt::pre_exec(&mut command, || {
            match libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) {
                0 => Ok(()),
                _ => Err(io::Error::last_os_error()),
            }
        });
    }
    command
}

/// What the server prints could name what it was asked, so none of it is kept.
fn quiet(program: &OsStr) -> Command {
    let mut command = Command::new(program);
    command.stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // CREATE_NO_WINDOW
    command
}

impl Engine {
    /// Loads the model and waits until it can answer. `more` goes to the server as it is.
    /// `eyes` is the file that lets the model see, if it has one.
    pub fn start(program: &Path, model: &Path, eyes: Option<&Path>, more: &[String], cancelled: &dyn Fn() -> bool) -> Result<Self, String> {
        if !program.is_file() {
            return Err("This version of the app can't run a model file itself. Use your own server or a remote service.".into());
        }
        let mut bytes = [0u8; 24];
        getrandom::fill(&mut bytes).map_err(|e| format!("Couldn't make a key for the model: {e}"))?;
        let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        // Free a moment ago, which is as sure as it gets.
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).and_then(|l| l.local_addr()).map_err(|e| format!("Couldn't start the model: {e}"))?.port();

        let this = std::env::current_exe().map_err(|e| format!("Couldn't start the model: {e}"))?;
        let mut guard = quiet(this.as_os_str())
            .arg(GUARD)
            .arg(program)
            .arg("--model")
            .arg(model)
            .args(["--host", "127.0.0.1", "--port", &port.to_string(), "--ctx-size", CONTEXT, "--parallel", "1"])
            .args(["--no-ui", "--no-slots", "--offline", "--reasoning", "off", "--no-chat-input-special"])
            .args(eyes.into_iter().flat_map(|eyes| [OsStr::new("--mmproj"), eyes.as_os_str()]))
            .args(more)
            // Not an argument, because other programs can see those.
            .env("LLAMA_API_KEY", &key)
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Couldn't start the model: {e}"))?;
        let line = guard.stdin.take();
        let base = Url::parse(&format!("http://127.0.0.1:{port}/v1/")).map_err(|e| e.to_string())?;
        let mut engine = Engine { base, key, guard, line };
        engine.wait_until_ready(cancelled)?;
        Ok(engine)
    }

    fn wait_until_ready(&mut self, cancelled: &dyn Fn() -> bool) -> Result<(), String> {
        let http = reqwest::blocking::Client::builder().timeout(Duration::from_secs(2)).no_proxy().build().map_err(|e| e.to_string())?;
        let health = self.base.join("/health").map_err(|e| e.to_string())?;
        let started = Instant::now();
        loop {
            if cancelled() {
                return Err(CANCELLED.into());
            }
            if self.guard.try_wait().map_err(|e| e.to_string())?.is_some() {
                return Err("The model file couldn't be loaded. It may be damaged, too big for this computer, or a kind this version doesn't know.".into());
            }
            if http.get(health.clone()).send().is_ok_and(|r| r.status().is_success()) {
                return Ok(());
            }
            if started.elapsed() > LOADING {
                return Err("The model took too long to load. Try a smaller one.".into());
            }
            std::thread::sleep(LOOK);
        }
    }

    pub fn client(&self) -> Result<Client, String> {
        Client::engine(self.base.clone(), &self.key)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        drop(self.line.take());
        let started = Instant::now();
        while started.elapsed() < STOPPING {
            if !matches!(self.guard.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(LOOK / 4);
        }
        let _ = self.guard.kill();
        let _ = self.guard.wait();
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    /// Linux ends the server with the thread that started it, which in the guard is
    /// the only one that lasts. So a thread stands in for a guard that was killed.
    #[test]
    fn the_server_ends_with_a_guard_that_is_killed() {
        let mut server = std::thread::spawn(|| server(OsStr::new("sleep")).arg("30").spawn().unwrap()).join().unwrap();
        let started = Instant::now();
        while server.try_wait().unwrap().is_none() {
            if started.elapsed() > STOPPING {
                server.kill().unwrap();
                panic!("the server was left running");
            }
            std::thread::sleep(LOOK / 4);
        }
    }
}
