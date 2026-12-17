//! How a dropped `ExtensionHost` ends its process: utilityProcess.ts `waitForExit(extensionHostGraceTimeMs)`.

use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::*;

/// A stand-in host: `sh -c script` with the host's end of the socket as its stdin, so its stdin receives the framed
/// Terminate message. `$DIR` is the test's folder.
fn fake_host(script: &str, dir: &Path, grace: Duration) -> (ExtensionHost, i32) {
    fake_host_with(Command::new("sh"), script, dir, grace)
}

/// `fake_host` started by `sh`, which is `sh` itself or the command that execs it.
fn fake_host_with(mut sh: Command, script: &str, dir: &Path, grace: Duration) -> (ExtensionHost, i32) {
    let (stream, peer) = Stream::pair().unwrap();
    let child = sh.arg("-c").arg(script).env("DIR", dir).stdin(Stdio::from(OwnedFd::from(peer))).spawn().unwrap();
    let pid = i32::try_from(child.id()).unwrap();
    (ExtensionHost::fake(child, stream, Inbox::default(), grace), pid)
}

fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("exthost-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

fn read(dir: &Path, file: &str) -> String {
    std::fs::read_to_string(dir.join(file)).unwrap_or_default()
}

/// Waits until the file is written, for at most 5 s.
fn written(dir: &Path, file: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(5);
    while read(dir, file).is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    read(dir, file)
}

/// extHostExtensionService.ts `terminate`: the host runs `deactivate` once Terminate arrives and exits after it; the
/// drop leaves it that time (the window closes at once), and `wait_for_exits` (the app's quit) waits for it. Its own
/// children are not signalled, as under VS Code: utilityProcess.ts kills the host process alone.
#[test]
fn a_dropped_host_deactivates_before_it_exits() {
    let dir = test_dir("deactivate");
    let script = r#"sleep 30 & echo $! > "$DIR/child.pid"; [ "$(dd bs=1 skip=13 count=1 2>/dev/null | od -An -tu1)" -eq 3 ] || exit 1; sleep 1; echo deactivated > "$DIR/log""#;
    let (host, pid) = fake_host(script, &dir, GRACE_TIME);
    let grandchild: i32 = written(&dir, "child.pid").trim().parse().unwrap();
    let reaped = host.lifetime.as_ref().unwrap().0.clone();
    let started = Instant::now();
    drop(host);
    let dropped_in = started.elapsed();
    reaped.wait_until(Instant::now() + EXIT_BOUND);
    let log = read(&dir, "log");
    let (host_alive, grandchild_alive) = (alive(pid), alive(grandchild));
    // SAFETY: ends the test's own sleep.
    unsafe { libc::kill(grandchild, libc::SIGKILL) };
    let _ = std::fs::remove_dir_all(&dir);
    assert!(dropped_in < Duration::from_millis(500), "the drop returned after {dropped_in:?}");
    assert_eq!((log.as_str(), host_alive, grandchild_alive), ("deactivated\n", false, true));
}

/// utilityProcess.ts `waitForExit`: a host still running after its grace time gets `kill()` (SIGTERM on POSIX), and
/// Chromium's reaper sends SIGKILL to one that ignores that too.
#[test]
fn a_dropped_host_that_does_not_exit_is_terminated_after_its_grace_then_killed() {
    let dir = test_dir("hung");
    let script = r#"trap 'echo term >> "$DIR/log"' TERM; echo up > "$DIR/up"; while :; do sleep 0.05; done"#;
    let (host, pid) = fake_host(script, &dir, Duration::from_millis(300));
    written(&dir, "up");
    drop(host);
    std::thread::sleep(Duration::from_millis(150));
    let in_grace = alive(pid);
    let deadline = Instant::now() + Duration::from_secs(5);
    while alive(pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let log = read(&dir, "log");
    let exited = !alive(pid);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!((in_grace, log.lines().next(), exited), (true, Some("term"), true));
}

/// On Linux the host starts under `setpriv --pdeathsig KILL` (`background_command`), and the kernel kills it when the thread
/// that spawned it ends. That thread, the window's `exthost-session`, ends right after the drop: it lives on until the
/// host it spawned exited or was killed, so the host still gets its grace time to deactivate.
#[cfg(target_os = "linux")]
#[test]
fn a_host_dropped_by_its_spawning_thread_keeps_its_grace_under_pdeathsig() {
    assert!(setpriv().is_some(), "util-linux's setpriv is installed");
    let dir = test_dir("pdeathsig");
    let script = r#"echo up > "$DIR/up"; [ "$(dd bs=1 skip=13 count=1 2>/dev/null | od -An -tu1)" -eq 3 ] || exit 1; sleep 1; echo deactivated > "$DIR/log""#;
    let session_dir = dir.clone();
    let started = Instant::now();
    let session = std::thread::Builder::new()
        .name("exthost-session".into())
        .spawn(move || {
            let (host, pid) = fake_host_with(background_command("sh"), script, &session_dir, GRACE_TIME);
            // `sh` runs: setpriv armed the signal before it exec'd it.
            written(&session_dir, "up");
            let dropped = Instant::now();
            drop(host);
            (pid, dropped.elapsed())
        })
        .unwrap();
    let (pid, dropped_in) = session.join().unwrap();
    let session_lived = started.elapsed();
    let log = read(&dir, "log");
    let host_alive = alive(pid);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(dropped_in < Duration::from_millis(500), "the drop returned after {dropped_in:?}");
    assert!(session_lived < GRACE_TIME + KILL_WAIT + Duration::from_secs(1), "the session thread lived {session_lived:?}");
    assert_eq!((log.as_str(), host_alive), ("deactivated\n", false));
}

/// Run quit in its own app process so closing admission to new hosts cannot affect other tests.
#[test]
fn quit_reaps_hosts_paused_during_startup() {
    const PHASE: &str = "RSCODE_TEST_PAUSED_HOST";
    if let Ok(phase) = std::env::var(PHASE) {
        let dir = test_dir("paused-launch");
        let entry = dir.join("paused.cjs");
        std::fs::write(&entry, r#"
            const paused = () => require('fs').writeFileSync(process.env.MARKER, String(process.pid));
            if (process.env.PHASE === 'connect') {
                paused();
            } else {
                const socket = require('net').connect(process.env.VSCODE_EXTHOST_IPC_HOOK, () => {
                    if (process.env.PHASE === 'ready') return paused();
                    let received = Buffer.alloc(0);
                    socket.on('data', chunk => {
                        received = Buffer.concat([received, chunk]);
                        while (received.length >= 13) {
                            const end = 13 + received.readUInt32BE(9);
                            if (received.length < end) break;
                            if (received[0] === 1) paused(); // init data from the parent
                            received = received.subarray(end);
                        }
                    });
                    socket.write(Buffer.from([1,0,0,0,1,0,0,0,0,0,0,0,1,2]));
                });
            }
            // The test removes its directory on failure as well, so even a regressed parent leaves no child.
            setInterval(() => {
                if (!require('fs').existsSync(__filename)) process.exit(1);
            }, 100);
        "#).unwrap();
        let marker = dir.join("pid").to_str().unwrap().to_owned();
        let start = std::thread::spawn(move || {
            ExtensionHost::start(HostOptions { runtime: Runtime::Node, entry: &entry, extra_env: vec![("PHASE".into(), phase), ("MARKER".into(), marker)], extra_args: vec![], inbox: Inbox::default() }, &serde_json::json!({}))
        });
        let pid = written(&dir, "pid").trim().parse::<i32>().expect("paused host pid");
        wait_for_exits();
        let reaped = !alive(pid);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(reaped, "quit returned before reaping the paused host");
        assert!(start.join().unwrap().is_err(), "quit cancels the startup");
        assert!(HostLifetime::register().is_err(), "a late launch must not enter shutdown");
        return;
    }
    let mut failures = Vec::new();
    for phase in ["connect", "ready", "initialized"] {
        let result = Command::new(std::env::current_exe().unwrap())
            .args(["exit_tests::quit_reaps_hosts_paused_during_startup", "--exact", "--nocapture"])
            .env(PHASE, phase).output().unwrap();
        if !result.status.success() {
            failures.push(format!("{phase}: {}", String::from_utf8_lossy(&result.stderr)));
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}
