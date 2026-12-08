//! Share a live session with a teammate over Tailscale (#14).
//!
//! `hive share` serves one session (an agent from the launcher, or a new
//! shell with `--shell`) on this computer's Tailscale address. It prints a
//! `hive join <address>/<token>` line; a teammate on the same tailnet runs
//! it in any terminal to watch the session live, and to type into it when
//! shared with `--write`. Tailscale encrypts the connection end to end and
//! only admits devices on the tailnet; the random token keeps out everyone
//! else on it. Nothing goes through a cloud service, and sharing stops when
//! `hive share` exits.
//!
//! The share process is a proxy: each joiner gets its own connection to the
//! session's holder as a guest (see agent_session.rs), so the owner's tab is
//! untouched and the holder enforces read-only.

#[cfg(test)]
#[path = "session_share_tests.rs"]
mod tests;

/// Handshake a joiner sends: `HIVE-JOIN 1 <token>\n`. The answer is
/// `OK <0|1>\n` (1 = may type) or `ERR <reason>\n`.
const HELLO: &str = "HIVE-JOIN 1";

/// Byte that leaves a joined session (Ctrl+]), as in telnet.
const LEAVE_KEY: u8 = 0x1d;

#[derive(Debug, Default, PartialEq, Eq)]
struct ShareArgs {
    session: Option<String>,
    write: bool,
    shell: bool,
    bind: Option<String>,
    port: u16,
}

fn parse_share_args(args: &[String]) -> Result<ShareArgs, String> {
    let mut parsed = ShareArgs::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--write" | "-w" => parsed.write = true,
            "--shell" => parsed.shell = true,
            "--bind" => parsed.bind = Some(iter.next().ok_or("--bind needs an address")?.clone()),
            "--port" => {
                parsed.port = iter
                    .next()
                    .and_then(|port| port.parse().ok())
                    .ok_or("--port needs a number")?
            }
            "-h" | "--help" => return Err(String::new()),
            other if other.starts_with('-') => return Err(format!("unknown option {other}")),
            other if parsed.session.is_none() => parsed.session = Some(other.to_owned()),
            other => return Err(format!("unexpected argument {other}")),
        }
    }
    if parsed.shell && parsed.session.is_some() {
        return Err("give a session id or --shell, not both".to_owned());
    }
    Ok(parsed)
}

const SHARE_USAGE: &str = "\
Usage: hive share [SESSION] [--write] [--shell] [--bind ADDRESS] [--port PORT]

Share a running agent session with a teammate on your Tailscale network.

  SESSION         the session to share (needed when more than one is running)
  --shell         start a new shell here and share it
  --write         let the teammate type too (default: they only watch)
  --bind ADDRESS  listen on this address instead of your Tailscale address
  --port PORT     listen on this port (default: any free port)";

const JOIN_USAGE: &str = "\
Usage: hive join ADDRESS:PORT/TOKEN

Join a session someone shared with `hive share`. Press Ctrl+] to leave.";

/// A `hive join` target: `host:port/token`.
#[derive(Debug, PartialEq, Eq)]
struct JoinTarget {
    address: String,
    token: String,
}

fn parse_join_target(value: &str) -> Option<JoinTarget> {
    let (address, token) = value.trim().rsplit_once('/')?;
    let address = address.trim_start_matches("hive://");
    let (host, port) = address.rsplit_once(':')?;
    port.parse::<u16>().ok()?;
    if host.is_empty() || token.is_empty() || !token.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some(JoinTarget {
        address: address.to_owned(),
        token: token.to_owned(),
    })
}

/// A new share token: 32 hex characters (128 random bits).
fn new_token() -> String {
    rand::random::<[u8; 16]>()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Compares in constant time, so a wrong token's timing reveals nothing.
fn tokens_match(given: &str, expected: &str) -> bool {
    given.len() == expected.len()
        && given
            .bytes()
            .zip(expected.bytes())
            .fold(0u8, |diff, (a, b)| diff | (a ^ b))
            == 0
}

/// The answer to a joiner's handshake line.
fn check_hello(line: &str, token: &str, write: bool) -> Result<String, String> {
    let given = line
        .trim_end()
        .strip_prefix(HELLO)
        .and_then(|rest| rest.strip_prefix(' '))
        .ok_or("not a hive join request")?;
    if tokens_match(given, token) {
        Ok(format!("OK {}\n", u8::from(write)))
    } else {
        Err("wrong token".to_owned())
    }
}

/// Is `ip` in Tailscale's address range (100.64.0.0/10)?
fn is_tailscale_ip(ip: std::net::Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 100 && (64..128).contains(&b)
}

/// Runs `hive share ...` or `hive join ...` and exits, before any app setup.
pub fn run_if_requested() -> Option<anyhow::Result<()>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or_default();
    match args.first().map(String::as_str) {
        Some("share") => Some(match parse_share_args(rest) {
            Ok(parsed) => imp::share(parsed),
            Err(err) if err.is_empty() => {
                println!("{SHARE_USAGE}");
                Ok(())
            }
            Err(err) => Err(anyhow::anyhow!("{err}\n\n{SHARE_USAGE}")),
        }),
        Some("join") => Some(match rest.first().map(String::as_str) {
            Some("-h" | "--help") | None => {
                println!("{JOIN_USAGE}");
                Ok(())
            }
            Some(value) => match parse_join_target(value) {
                Some(target) => imp::join(target),
                None => Err(anyhow::anyhow!(
                    "{value} isn't a join address (it looks like 100.x.y.z:PORT/TOKEN)"
                )),
            },
        }),
        _ => None,
    }
}

#[cfg(not(unix))]
mod imp {
    use super::*;

    pub(super) fn share(_args: ShareArgs) -> anyhow::Result<()> {
        anyhow::bail!("hive share works on macOS and Linux for now")
    }

    pub(super) fn join(_target: JoinTarget) -> anyhow::Result<()> {
        anyhow::bail!("hive join works on macOS and Linux for now")
    }
}

#[cfg(unix)]
mod imp {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
    use std::os::unix::net::UnixStream;
    use std::path::PathBuf;
    use std::time::Duration;

    use anyhow::{Context, Result, anyhow, bail};

    use super::*;
    use crate::agent_session::{
        self, FRAME_DATA, FRAME_EXIT, FRAME_GUEST, FRAME_RESIZE, SHELL_AGENT, SessionMeta,
        encode_frame, parse_resize, read_frame,
    };

    pub(super) fn share(args: ShareArgs) -> Result<()> {
        let dir = agent_session::sessions_dir().context("no home directory")?;
        let ip = match &args.bind {
            Some(address) => address
                .parse::<IpAddr>()
                .with_context(|| format!("{address} isn't an IP address"))?,
            None => IpAddr::V4(tailscale_ip().ok_or_else(|| {
                anyhow!(
                    "Tailscale isn't connected on this computer. Start Tailscale and sign in, \
                     or pass --bind <address> to share on another network."
                )
            })?),
        };

        let (session_id, title, agent) = if args.shell {
            let id = agent_session::new_id();
            (id, "Shared shell".to_owned(), SHELL_AGENT.to_owned())
        } else {
            let meta = pick_session(args.session.as_deref())?;
            (meta.id, meta.title, meta.agent)
        };
        let socket = agent_session::socket_path(&dir, &session_id);

        let listener = TcpListener::bind(SocketAddr::new(ip, args.port))
            .with_context(|| format!("couldn't listen on {ip}"))?;
        let address = listener.local_addr()?;
        let token = new_token();
        let mode = if args.write {
            "your teammate can watch and type"
        } else {
            "read-only: your teammate can watch, not type"
        };
        println!(
            "Sharing \"{title}\" ({agent}) over Tailscale, {mode}.\n\
             Send this to a teammate on your tailnet; they run it in any terminal:\n\n  \
             hive join {address}/{token}\n"
        );

        let quiet = args.shell;
        let write = args.write;
        let serve_socket = socket.clone();
        let serve = move || {
            for stream in listener.incoming().flatten() {
                let socket = serve_socket.clone();
                let token = token.clone();
                std::thread::spawn(move || {
                    let peer = stream.peer_addr().ok();
                    match serve_joiner(stream, &socket, &token, write, quiet) {
                        Ok(()) if !quiet => {
                            if let Some(peer) = peer {
                                eprintln!("{} left", peer.ip());
                            }
                        }
                        Err(err) if !quiet => {
                            if let Some(peer) = peer {
                                eprintln!("{}: {err}", peer.ip());
                            }
                        }
                        _ => {}
                    }
                });
            }
        };

        if args.shell {
            println!("Your shell starts now; sharing stops when you exit it.\n");
            std::thread::spawn(serve);
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_owned());
            agent_session::imp::run(agent_session::Args {
                mode: agent_session::Mode::Run,
                id: session_id,
                agent,
                title,
                command: vec![shell, "-l".to_owned()],
                size: None,
            })
        } else {
            println!("Press Ctrl+C to stop sharing.");
            serve();
            Ok(())
        }
    }

    /// The session to share: the one named, or the only one running.
    fn pick_session(wanted: Option<&str>) -> Result<SessionMeta> {
        let sessions: Vec<SessionMeta> = agent_session::live_sessions()
            .into_iter()
            .filter(|meta| meta.agent != SHELL_AGENT)
            .collect();
        if let Some(wanted) = wanted {
            return sessions
                .into_iter()
                .find(|meta| meta.id == wanted || meta.title == wanted)
                .ok_or_else(|| anyhow!("no running session is called {wanted}"));
        }
        match sessions.len() {
            0 => bail!(
                "No agent sessions are running. Start one from the task launcher (⌘⌥N) or \
                 `hive agents start`, or share a new shell with `hive share --shell`."
            ),
            1 => Ok(sessions.into_iter().next().expect("one session")),
            _ => {
                let list: Vec<String> = sessions
                    .iter()
                    .map(|meta| format!("  {}  {} ({})", meta.id, meta.title, meta.agent))
                    .collect();
                bail!(
                    "Several sessions are running; name the one to share:\n{}\n\n  \
                     hive share <id>",
                    list.join("\n")
                )
            }
        }
    }

    /// Checks a joiner's token, then relays between it and the holder.
    fn serve_joiner(
        stream: TcpStream,
        socket: &PathBuf,
        token: &str,
        write: bool,
        quiet: bool,
    ) -> Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut line = String::new();
        (&mut reader).take(128).read_line(&mut line)?;
        let mut writer = stream.try_clone()?;
        let answer = match check_hello(&line, token, write) {
            Ok(answer) => answer,
            Err(reason) => {
                let _ = writer.write_all(format!("ERR {reason}\n").as_bytes());
                bail!("refused ({reason})");
            }
        };
        let mut holder = UnixStream::connect(socket)
            .map_err(|_| anyhow!("the shared session has ended"))
            .inspect_err(|_| {
                let _ = writer.write_all(b"ERR the shared session has ended\n");
            })?;
        holder.write_all(&encode_frame(FRAME_GUEST, &[u8::from(write)]))?;
        writer.write_all(answer.as_bytes())?;
        stream.set_read_timeout(None)?;
        if let (Ok(peer), false) = (stream.peer_addr(), quiet) {
            eprintln!("{} joined", peer.ip());
        }

        // Joiner -> holder (the holder ignores typing from read-only guests).
        let mut holder_writer = holder.try_clone()?;
        let mut joiner_reader = reader;
        let upstream = std::thread::spawn(move || {
            let _ = std::io::copy(&mut joiner_reader, &mut holder_writer);
            let _ = holder_writer.shutdown(std::net::Shutdown::Both);
        });
        // Holder -> joiner.
        let _ = std::io::copy(&mut holder, &mut writer);
        let _ = stream.shutdown(std::net::Shutdown::Both);
        let _ = upstream.join();
        Ok(())
    }

    /// This computer's Tailscale IPv4 address: from the Tailscale CLI, or
    /// the network interface that has one.
    fn tailscale_ip() -> Option<Ipv4Addr> {
        // The CLI still prints the last address while Tailscale is stopped,
        // so only an address that is on an interface right now counts.
        let up = interface_ips();
        let clis = [
            "tailscale",
            "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
        ];
        for cli in clis {
            if let Ok(output) = std::process::Command::new(cli).args(["ip", "-4"]).output()
                && output.status.success()
                && let Some(ip) = String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .find_map(|line| line.trim().parse::<Ipv4Addr>().ok())
                    .filter(|ip| is_tailscale_ip(*ip) && up.contains(ip))
            {
                return Some(ip);
            }
        }
        up.into_iter().find(|ip| is_tailscale_ip(*ip))
    }

    fn interface_ips() -> Vec<Ipv4Addr> {
        let mut ips = Vec::new();
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        if unsafe { libc::getifaddrs(&mut list) } != 0 {
            return ips;
        }
        let mut entry = list;
        while !entry.is_null() {
            let addr = unsafe { (*entry).ifa_addr };
            if !addr.is_null() && i32::from(unsafe { (*addr).sa_family }) == libc::AF_INET {
                let addr = unsafe { &*(addr as *const libc::sockaddr_in) };
                ips.push(Ipv4Addr::from(u32::from_be(addr.sin_addr.s_addr)));
            }
            entry = unsafe { (*entry).ifa_next };
        }
        unsafe { libc::freeifaddrs(list) };
        ips
    }

    pub(super) fn join(target: JoinTarget) -> Result<()> {
        let address = target
            .address
            .to_socket_addrs()
            .with_context(|| format!("couldn't find {}", target.address))?
            .next()
            .with_context(|| format!("couldn't find {}", target.address))?;
        let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(8))
            .with_context(|| {
                format!(
                    "couldn't reach {address}. Check that both computers are on the same \
                     tailnet and that the share is still running."
                )
            })?;
        stream.write_all(format!("{HELLO} {}\n", target.token).as_bytes())?;

        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut answer = String::new();
        (&mut reader).take(256).read_line(&mut answer)?;
        stream.set_read_timeout(None)?;
        let may_type = match answer.trim_end() {
            "OK 1" => true,
            "OK 0" => false,
            other => bail!(
                "the share refused to let you in: {}",
                other.strip_prefix("ERR ").unwrap_or("no answer")
            ),
        };
        println!(
            "Joined {}. {} Press Ctrl+] to leave.",
            target.address,
            if may_type {
                "You can type into it."
            } else {
                "You can watch; typing is off."
            }
        );

        let raw = agent_session::imp::RawMode::enable();
        let mut writer = stream.try_clone()?;
        let left = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let pressed_leave = left.clone();
        std::thread::spawn(move || {
            let mut stdin = std::io::stdin();
            let mut buf = [0u8; 8192];
            while let Ok(n) = stdin.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let input = &buf[..n];
                if let Some(leave) = input.iter().position(|b| *b == LEAVE_KEY) {
                    if may_type && leave > 0 {
                        let _ = writer.write_all(&encode_frame(FRAME_DATA, &input[..leave]));
                    }
                    pressed_leave.store(true, std::sync::atomic::Ordering::SeqCst);
                    let _ = writer.shutdown(std::net::Shutdown::Both);
                    break;
                }
                if may_type && writer.write_all(&encode_frame(FRAME_DATA, input)).is_err() {
                    break;
                }
            }
        });

        let mut stdout = std::io::stdout();
        let mut warned_size = false;
        let outcome = loop {
            match read_frame(&mut reader) {
                Ok((FRAME_DATA, payload)) => {
                    stdout.write_all(&payload)?;
                    stdout.flush()?;
                }
                Ok((FRAME_RESIZE, payload)) => {
                    let ours = agent_session::imp::terminal_size(libc::STDOUT_FILENO);
                    if let (Some((cols, rows)), Some((our_cols, our_rows))) =
                        (parse_resize(&payload), ours)
                        && (our_cols < cols || our_rows < rows)
                        && !warned_size
                    {
                        warned_size = true;
                        let _ = write!(
                            stdout,
                            "\r\n[hive: the shared screen is {cols}x{rows}, this window is \
                             {our_cols}x{our_rows}; enlarge it to see everything]\r\n"
                        );
                    }
                }
                Ok((FRAME_EXIT, _)) => break "The shared session ended.",
                Ok(_) => {}
                Err(_) if left.load(std::sync::atomic::Ordering::SeqCst) => {
                    break "Left the shared session.";
                }
                Err(_) => break "The shared session closed.",
            }
        };
        drop(raw);
        println!("\r\n{outcome}");
        // The stdin thread may still be blocked reading; leave without it.
        std::process::exit(0);
    }
}
