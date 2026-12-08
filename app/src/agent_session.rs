//! Agent sessions that survive quitting Hive (#9).
//!
//! A launched agent doesn't run in its tab's shell directly. The tab runs
//! `"$HIVE_BIN" --agent-session run <id> -- claude '<task>'`, which starts a
//! small background process (the *holder*) that owns the agent's terminal,
//! then attaches to it and relays bytes both ways. The relay is transparent,
//! so Hive still sees everything the agent prints, hook status included.
//!
//! When Hive quits it first writes a marker file; a holder that loses its
//! tab right after that keeps the agent running, and Hive reattaches it on
//! the next start. A holder that loses its tab without the marker (the user
//! closed the tab) hangs up the agent, like closing a terminal always did.
//!
//! A holder also takes *guests*: read-only (or typing) viewers that don't
//! own the tab, which is how `hive share` shows a session to a teammate
//! (see session_share.rs).
//!
//! Unix only. On Windows agents run in their tab as before.

#[cfg(test)]
#[path = "agent_session_tests.rs"]
mod tests;

use std::path::PathBuf;
#[cfg(unix)]
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// The flag that selects this mode: `hive --agent-session run|hold ...`.
pub const FLAG: &str = "--agent-session";

/// Output kept for replay when a tab reattaches.
const REPLAY_BYTES: usize = 512 * 1024;

/// How recent the quit marker must be for a holder to outlive its tab.
#[cfg(unix)]
const QUIT_MARKER_FRESH: Duration = Duration::from_secs(20);

/// Frame types. A frame is `[type: u8][len: u32 BE][payload]`.
pub(crate) const FRAME_DATA: u8 = 1;
pub(crate) const FRAME_RESIZE: u8 = 2;
pub(crate) const FRAME_EXIT: u8 = 3;
/// A guest's first frame (instead of a tab's resize). Payload: one byte,
/// 1 if the guest may type, else 0. Guests get the session size as a resize
/// frame, then the replay and live output.
pub(crate) const FRAME_GUEST: u8 = 4;

/// The `agent` of a plain shell started by `hive share --shell`. Such a
/// session ends with its tab, even when Hive quits.
pub(crate) const SHELL_AGENT: &str = "shell";

/// Guests connected to one holder at most.
#[cfg(unix)]
const MAX_GUESTS: usize = 8;

/// What a holder records about its agent, so Hive can reattach it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionMeta {
    pub id: String,
    /// Launcher agent slug: `claude`, `codex` or `gemini`.
    pub agent: String,
    pub title: String,
    pub cwd: PathBuf,
    /// The agent command, shell-quoted (what follows `--`).
    pub command: String,
    pub holder_pid: u32,
    /// Whether a tab is attached right now.
    pub attached: bool,
}

/// `~/.hive/sessions` (short, because Unix socket paths are limited to
/// ~104 bytes on macOS).
pub fn sessions_dir() -> Option<PathBuf> {
    warp_core::paths::warp_home_config_dir().map(|dir| dir.join("sessions"))
}

pub(crate) fn socket_path(dir: &std::path::Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.sock"))
}

fn meta_path(dir: &std::path::Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.json"))
}

fn quit_marker_path(dir: &std::path::Path) -> PathBuf {
    dir.join(".quitting")
}

/// A new session id: 12 hex characters.
pub fn new_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    // RandomState is seeded randomly per process; mix in time and pid too.
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
    );
    hasher.write_u32(std::process::id());
    format!("{:012x}", hasher.finish() & 0xffff_ffff_ffff)
}

/// The command a launched agent's tab runs: the agent behind a holder.
/// `agent_command` is the shell command that starts the agent (already
/// quoted), so it can follow `--` as-is.
pub fn session_command(id: &str, agent: &str, title: &str, agent_command: &str) -> String {
    format!(
        "\"$HIVE_BIN\" {FLAG} run {id} --agent {} --title {} -- {agent_command}",
        shell_words::quote(agent),
        shell_words::quote(title),
    )
}

/// If `command` is a [`session_command`], the agent command inside it.
/// Used to recognise the agent behind the wrapper.
pub fn inner_agent_command(command: &str) -> Option<&str> {
    let after_flag = command.split_once(&format!(" {FLAG} run "))?.1;
    after_flag
        .split_once(" -- ")
        .map(|(_, inner)| inner.trim_start())
}

/// Keep the last [`REPLAY_BYTES`] of output, starting after a line break so
/// replay doesn't begin inside an escape sequence.
fn trim_replay(buffer: &mut Vec<u8>) {
    if buffer.len() <= REPLAY_BYTES {
        return;
    }
    let mut start = buffer.len() - REPLAY_BYTES;
    if let Some(newline) = buffer[start..].iter().position(|b| *b == b'\n') {
        start += newline + 1;
    }
    buffer.drain(..start);
}

pub(crate) fn encode_frame(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(payload.len() + 5);
    frame.push(kind);
    frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    frame.extend_from_slice(payload);
    frame
}

pub(crate) fn resize_payload(cols: u16, rows: u16) -> [u8; 4] {
    let [c1, c2] = cols.to_be_bytes();
    let [r1, r2] = rows.to_be_bytes();
    [c1, c2, r1, r2]
}

pub(crate) fn parse_resize(payload: &[u8]) -> Option<(u16, u16)> {
    let [c1, c2, r1, r2] = payload.try_into().ok()?;
    Some((u16::from_be_bytes([c1, c2]), u16::from_be_bytes([r1, r2])))
}

pub(crate) fn read_frame(reader: &mut impl std::io::Read) -> std::io::Result<(u8, Vec<u8>)> {
    let mut header = [0u8; 5];
    reader.read_exact(&mut header)?;
    let len = u32::from_be_bytes([header[1], header[2], header[3], header[4]]) as usize;
    if len > 16 * 1024 * 1024 {
        return Err(std::io::Error::other("frame too large"));
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;
    Ok((header[0], payload))
}

/// Parsed `--agent-session` arguments.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Args {
    pub(crate) mode: Mode,
    pub(crate) id: String,
    pub(crate) agent: String,
    pub(crate) title: String,
    pub(crate) command: Vec<String>,
    pub(crate) size: Option<(u16, u16)>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Run,
    Hold,
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut iter = args.iter();
    let mode = match iter.next().map(String::as_str) {
        Some("run") => Mode::Run,
        Some("hold") => Mode::Hold,
        other => return Err(format!("expected run or hold, got {other:?}")),
    };
    let id = iter.next().ok_or("missing session id")?.clone();
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(format!("bad session id {id:?}"));
    }
    let (mut agent, mut title, mut size) = (String::new(), String::new(), None);
    let mut command = Vec::new();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--agent" => agent = iter.next().cloned().unwrap_or_default(),
            "--title" => title = iter.next().cloned().unwrap_or_default(),
            "--size" => {
                size = iter.next().and_then(|value| {
                    let (cols, rows) = value.split_once('x')?;
                    Some((cols.parse().ok()?, rows.parse().ok()?))
                })
            }
            "--" => {
                command = iter.cloned().collect();
                break;
            }
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(Args {
        mode,
        id,
        agent,
        title,
        command,
        size,
    })
}

/// Runs `hive --agent-session ...` and exits, before any app setup.
pub fn run_if_requested() -> Option<anyhow::Result<()>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some(FLAG) {
        return None;
    }
    let parsed = match parse_args(&args[1..]) {
        Ok(parsed) => parsed,
        Err(err) => return Some(Err(anyhow::anyhow!("hive {FLAG}: {err}"))),
    };
    #[cfg(unix)]
    {
        Some(imp::run(parsed))
    }
    #[cfg(not(unix))]
    {
        // No holders on Windows: run the agent directly.
        let _ = &parsed.mode;
        let mut command = parsed.command.into_iter();
        let program = command.next()?;
        let status = std::process::Command::new(program).args(command).status();
        Some(match status {
            Ok(status) => std::process::exit(status.code().unwrap_or(1)),
            Err(err) => Err(err.into()),
        })
    }
}

static APP_QUITTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether Hive is quitting (set by [`mark_app_quitting`]). The last session
/// snapshot then leaves out agent tabs, which reattach instead.
pub fn app_is_quitting() -> bool {
    APP_QUITTING.load(std::sync::atomic::Ordering::SeqCst)
}

/// Called as Hive quits, before its terminals close: holders that lose their
/// tab now keep their agent running.
pub fn mark_app_quitting() {
    APP_QUITTING.store(true, std::sync::atomic::Ordering::SeqCst);
    let Some(dir) = sessions_dir() else { return };
    if dir.is_dir() {
        let _ = std::fs::write(quit_marker_path(&dir), b"");
    }
}

/// Sessions whose agent is still running with no tab attached.
pub fn detached_sessions() -> Vec<SessionMeta> {
    live_sessions()
        .into_iter()
        .filter(|meta| !meta.attached && meta.agent != SHELL_AGENT)
        .collect()
}

/// Every session whose holder is running, attached or not.
pub fn live_sessions() -> Vec<SessionMeta> {
    let Some(dir) = sessions_dir() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut sessions: Vec<SessionMeta> = entries
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
        .filter_map(|entry| std::fs::read(entry.path()).ok())
        .filter_map(|bytes| serde_json::from_slice::<SessionMeta>(&bytes).ok())
        .filter(|meta| holder_alive(&dir, meta))
        .collect();
    sessions.sort_by(|a, b| a.id.cmp(&b.id));
    sessions
}

#[cfg(unix)]
fn holder_alive(dir: &std::path::Path, meta: &SessionMeta) -> bool {
    std::os::unix::net::UnixStream::connect(socket_path(dir, &meta.id))
        .map(|stream| {
            // Probe only: close without sending anything. The holder treats a
            // connection that never resized as a probe, not a tab.
            drop(stream);
            true
        })
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn holder_alive(_dir: &std::path::Path, _meta: &SessionMeta) -> bool {
    false
}

#[cfg(unix)]
pub(crate) mod imp {
    use std::fs::File;
    use std::io::{Read, Write};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::os::unix::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use anyhow::{Context, Result, anyhow};

    use super::*;

    pub(crate) fn run(args: Args) -> Result<()> {
        let dir = sessions_dir().context("no home directory")?;
        std::fs::create_dir_all(&dir)?;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
        match args.mode {
            Mode::Run => run_client(&dir, args),
            Mode::Hold => hold(&dir, args),
        }
    }

    pub(crate) fn terminal_size(fd: i32) -> Option<(u16, u16)> {
        let mut size: libc::winsize = unsafe { std::mem::zeroed() };
        let ok = unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut size) } == 0;
        (ok && size.ws_col > 0 && size.ws_row > 0).then_some((size.ws_col, size.ws_row))
    }

    fn set_terminal_size(fd: i32, (cols, rows): (u16, u16)) {
        let size = libc::winsize {
            ws_row: rows,
            ws_col: cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        unsafe { libc::ioctl(fd, libc::TIOCSWINSZ, &size) };
    }

    // ---- client: the tab side ------------------------------------------------

    fn run_client(dir: &Path, args: Args) -> Result<()> {
        let socket = socket_path(dir, &args.id);
        let stream = match UnixStream::connect(&socket) {
            Ok(stream) => stream,
            Err(_) => {
                if args.command.is_empty() {
                    return Err(anyhow!("agent session {} is no longer running", args.id));
                }
                start_holder(&args)?;
                connect_with_retry(&socket, Duration::from_secs(10))?
            }
        };
        attach(stream)
    }

    fn start_holder(args: &Args) -> Result<()> {
        let exe = std::env::current_exe()?;
        let mut command = Command::new(exe);
        command.arg(FLAG).arg("hold").arg(&args.id).args([
            "--agent",
            &args.agent,
            "--title",
            &args.title,
        ]);
        if let Some((cols, rows)) = terminal_size(libc::STDIN_FILENO) {
            command.args(["--size", &format!("{cols}x{rows}")]);
        }
        command
            .arg("--")
            .args(&args.command)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // A new session, so closing this tab's terminal doesn't hang it up.
        unsafe {
            command.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        command
            .spawn()
            .context("couldn't start the agent session")?;
        Ok(())
    }

    fn connect_with_retry(socket: &Path, timeout: Duration) -> Result<UnixStream> {
        let start = Instant::now();
        loop {
            match UnixStream::connect(socket) {
                Ok(stream) => return Ok(stream),
                Err(err) if start.elapsed() > timeout => {
                    return Err(anyhow!("agent session didn't start: {err}"));
                }
                Err(_) => std::thread::sleep(Duration::from_millis(30)),
            }
        }
    }

    /// Restores the terminal mode when dropped.
    pub(crate) struct RawMode {
        original: Option<nix::sys::termios::Termios>,
    }

    impl RawMode {
        pub(crate) fn enable() -> Self {
            use nix::sys::termios::{SetArg, cfmakeraw, tcgetattr, tcsetattr};
            let stdin = std::io::stdin();
            let original = tcgetattr(stdin.as_raw_fd()).ok();
            if let Some(original) = &original {
                let mut raw = original.clone();
                cfmakeraw(&mut raw);
                let _ = tcsetattr(stdin.as_raw_fd(), SetArg::TCSANOW, &raw);
            }
            Self { original }
        }
    }

    impl Drop for RawMode {
        fn drop(&mut self) {
            use nix::sys::termios::{SetArg, tcsetattr};
            if let Some(original) = &self.original {
                let _ = tcsetattr(std::io::stdin().as_raw_fd(), SetArg::TCSANOW, original);
            }
        }
    }

    fn attach(stream: UnixStream) -> Result<()> {
        let raw = RawMode::enable();
        let writer = Arc::new(Mutex::new(stream.try_clone()?));

        // Size first: it tells the holder this is a tab, not a probe.
        let mut last_size = terminal_size(libc::STDIN_FILENO).unwrap_or((80, 24));
        send(
            &writer,
            FRAME_RESIZE,
            &resize_payload(last_size.0, last_size.1),
        )?;

        let input_writer = writer.clone();
        std::thread::spawn(move || {
            let mut stdin = std::io::stdin();
            let mut buf = [0u8; 8192];
            while let Ok(n) = stdin.read(&mut buf) {
                if n == 0 || send(&input_writer, FRAME_DATA, &buf[..n]).is_err() {
                    break;
                }
            }
        });

        let resize_writer = writer.clone();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(200));
                if let Some(size) = terminal_size(libc::STDIN_FILENO)
                    && size != last_size
                {
                    last_size = size;
                    if send(
                        &resize_writer,
                        FRAME_RESIZE,
                        &resize_payload(size.0, size.1),
                    )
                    .is_err()
                    {
                        break;
                    }
                }
            }
        });

        let mut reader = stream;
        let mut stdout = std::io::stdout();
        loop {
            match read_frame(&mut reader) {
                Ok((FRAME_DATA, payload)) => {
                    stdout.write_all(&payload)?;
                    stdout.flush()?;
                }
                Ok((FRAME_EXIT, payload)) => {
                    drop(raw);
                    let code = payload.first().copied().unwrap_or(0);
                    std::process::exit(code as i32);
                }
                Ok(_) => {}
                Err(_) => {
                    drop(raw);
                    eprintln!("\r\nhive: the agent session ended unexpectedly");
                    std::process::exit(1);
                }
            }
        }
    }

    fn send(writer: &Arc<Mutex<UnixStream>>, kind: u8, payload: &[u8]) -> std::io::Result<()> {
        writer
            .lock()
            .map_err(|_| std::io::Error::other("poisoned"))?
            .write_all(&encode_frame(kind, payload))
    }

    // ---- holder: owns the agent's terminal ---------------------------------

    struct Shared {
        replay: Vec<u8>,
        client: Option<(u64, UnixStream)>,
        /// Viewers from `hive share`, each with a write timeout so a slow
        /// one is dropped instead of stalling the tab.
        guests: Vec<(u64, UnixStream)>,
        next_client: u64,
        size: (u16, u16),
    }

    impl Shared {
        /// Sends `frame` to every guest, dropping those that can't keep up.
        fn send_to_guests(&mut self, frame: &[u8]) {
            self.guests
                .retain_mut(|(_, guest)| guest.write_all(frame).is_ok());
        }
    }

    fn hold(dir: &Path, args: Args) -> Result<()> {
        let socket = socket_path(dir, &args.id);
        let meta_file = meta_path(dir, &args.id);
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket)?;
        std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600))?;

        let size = args.size.unwrap_or((80, 24));
        let pty = nix::pty::openpty(None, None)?;
        let master: OwnedFd = unsafe { OwnedFd::from_raw_fd(pty.master) };
        let slave: OwnedFd = unsafe { OwnedFd::from_raw_fd(pty.slave) };
        set_terminal_size(master.as_raw_fd(), size);

        let mut program = args.command.iter();
        let mut child_command = Command::new(program.next().context("no agent command")?);
        child_command
            .args(program)
            .stdin(Stdio::from(slave.try_clone()?))
            .stdout(Stdio::from(slave.try_clone()?))
            .stderr(Stdio::from(slave));
        unsafe {
            child_command.pre_exec(|| {
                libc::setsid();
                libc::ioctl(0, libc::TIOCSCTTY as _, 0);
                Ok(())
            });
        }
        let mut child = child_command.spawn().context("couldn't start the agent")?;
        let child_pid = child.id() as i32;

        let meta = SessionMeta {
            id: args.id.clone(),
            agent: args.agent.clone(),
            title: args.title.clone(),
            cwd: std::env::current_dir().unwrap_or_default(),
            command: shell_words::join(&args.command),
            holder_pid: std::process::id(),
            attached: false,
        };
        write_meta(&meta_file, &meta);
        let meta = Arc::new(Mutex::new(meta));

        let shared = Arc::new(Mutex::new(Shared {
            replay: Vec::new(),
            client: None,
            guests: Vec::new(),
            next_client: 0,
            size,
        }));

        // Agent output -> replay buffer and the attached tab.
        let mut master_reader = File::from(master.try_clone()?);
        let output_shared = shared.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 16384];
            while let Ok(n) = master_reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let mut state = output_shared.lock().unwrap();
                state.replay.extend_from_slice(&buf[..n]);
                trim_replay(&mut state.replay);
                let frame = encode_frame(FRAME_DATA, &buf[..n]);
                if let Some((_, client)) = state.client.as_mut()
                    && client.write_all(&frame).is_err()
                {
                    state.client = None;
                }
                state.send_to_guests(&frame);
            }
        });

        // Tabs attaching.
        let master_raw = master.as_raw_fd();
        let accept_shared = shared.clone();
        let accept_meta = meta.clone();
        let quit_marker = quit_marker_path(dir);
        let accept_meta_file = meta_file.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let shared = accept_shared.clone();
                let meta = accept_meta.clone();
                let quit_marker = quit_marker.clone();
                let meta_file = accept_meta_file.clone();
                std::thread::spawn(move || {
                    serve_client(
                        stream,
                        master_raw,
                        child_pid,
                        shared,
                        meta,
                        &meta_file,
                        &quit_marker,
                    )
                });
            }
        });

        let status = child.wait()?;
        let code = status.code().unwrap_or(1).clamp(0, 255) as u8;
        {
            let mut state = shared.lock().unwrap();
            let frame = encode_frame(FRAME_EXIT, &[code]);
            if let Some((_, client)) = state.client.as_mut() {
                let _ = client.write_all(&frame);
            }
            state.send_to_guests(&frame);
        }
        let _ = std::fs::remove_file(&socket);
        let _ = std::fs::remove_file(&meta_file);
        drop(master);
        std::process::exit(code as i32);
    }

    fn write_meta(path: &PathBuf, meta: &SessionMeta) {
        if let Ok(json) = serde_json::to_vec_pretty(meta) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(tmp, path);
            }
        }
    }

    fn serve_client(
        mut stream: UnixStream,
        master: i32,
        child_pid: i32,
        shared: Arc<Mutex<Shared>>,
        meta: Arc<Mutex<SessionMeta>>,
        meta_file: &PathBuf,
        quit_marker: &Path,
    ) {
        // A tab announces itself with its size, a guest with FRAME_GUEST.
        // Anything else is a probe.
        let size = match read_frame(&mut stream) {
            Ok((FRAME_RESIZE, payload)) => match parse_resize(&payload) {
                Some(size) => size,
                None => return,
            },
            Ok((FRAME_GUEST, payload)) => {
                let may_type = payload.first() == Some(&1);
                return serve_guest(stream, master, shared, may_type);
            }
            _ => return,
        };
        let Ok(writer) = stream.try_clone() else {
            return;
        };

        let client_id = {
            let mut state = shared.lock().unwrap();
            let client_id = state.next_client;
            state.next_client += 1;
            let mut writer = writer;
            // Replay what the agent printed, then go live (the old tab, if
            // any, is replaced).
            if !state.replay.is_empty() {
                let _ = writer.write_all(&encode_frame(FRAME_DATA, &state.replay));
            }
            state.client = Some((client_id, writer));
            // Same size as before: nudge it so the agent redraws its screen.
            if size == state.size && client_id > 0 {
                set_terminal_size(master, (size.0, size.1.saturating_sub(1).max(1)));
                std::thread::sleep(Duration::from_millis(30));
            }
            set_terminal_size(master, size);
            state.size = size;
            state.send_to_guests(&encode_frame(FRAME_RESIZE, &resize_payload(size.0, size.1)));
            client_id
        };
        set_attached(&meta, meta_file, true);

        let mut master_writer = unsafe { File::from_raw_fd(libc::dup(master)) };
        loop {
            match read_frame(&mut stream) {
                Ok((FRAME_DATA, payload)) => {
                    if master_writer.write_all(&payload).is_err() {
                        break;
                    }
                }
                Ok((FRAME_RESIZE, payload)) => {
                    if let Some(size) = parse_resize(&payload) {
                        set_terminal_size(master, size);
                        let mut state = shared.lock().unwrap();
                        state.size = size;
                        state.send_to_guests(&encode_frame(FRAME_RESIZE, &payload));
                    }
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }

        // The tab went away. Only act if no newer tab took over.
        let still_current = {
            let mut state = shared.lock().unwrap();
            let current = state
                .client
                .as_ref()
                .is_some_and(|(id, _)| *id == client_id);
            if current {
                state.client = None;
            }
            current
        };
        if !still_current {
            return;
        }
        set_attached(&meta, meta_file, false);
        let is_shell = meta.lock().unwrap().agent == SHELL_AGENT;
        if is_shell || !quit_marker_is_fresh(quit_marker) {
            // The user closed the tab: hang up the agent, as a terminal would.
            unsafe { libc::kill(-child_pid, libc::SIGHUP) };
        }
    }

    /// A viewer from `hive share`: the session's size, replay and live
    /// output, and its typing if allowed. It never resizes the agent or
    /// counts as the tab.
    fn serve_guest(
        mut stream: UnixStream,
        master: i32,
        shared: Arc<Mutex<Shared>>,
        may_type: bool,
    ) {
        let Ok(mut writer) = stream.try_clone() else {
            return;
        };
        let _ = writer.set_write_timeout(Some(Duration::from_secs(2)));
        let guest_id = {
            let mut state = shared.lock().unwrap();
            if state.guests.len() >= MAX_GUESTS {
                return;
            }
            let guest_id = state.next_client;
            state.next_client += 1;
            let (cols, rows) = state.size;
            let welcome = [
                encode_frame(FRAME_RESIZE, &resize_payload(cols, rows)),
                encode_frame(FRAME_DATA, &state.replay),
            ]
            .concat();
            if writer.write_all(&welcome).is_err() {
                return;
            }
            state.guests.push((guest_id, writer));
            guest_id
        };

        let mut master_writer = unsafe { File::from_raw_fd(libc::dup(master)) };
        while let Ok((kind, payload)) = read_frame(&mut stream) {
            if kind == FRAME_DATA && may_type && master_writer.write_all(&payload).is_err() {
                break;
            }
        }
        shared
            .lock()
            .unwrap()
            .guests
            .retain(|(id, _)| *id != guest_id);
    }

    fn set_attached(meta: &Arc<Mutex<SessionMeta>>, meta_file: &PathBuf, attached: bool) {
        let mut meta = meta.lock().unwrap();
        meta.attached = attached;
        write_meta(meta_file, &meta);
    }

    pub(super) fn quit_marker_is_fresh(marker: &Path) -> bool {
        std::fs::metadata(marker)
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age < QUIT_MARKER_FRESH)
    }
}
