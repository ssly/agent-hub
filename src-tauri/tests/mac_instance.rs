// Exercise the same Unix file lock and listener as the macOS GUI, without
// starting Tauri or interfering with the current user's running application.
#![cfg(unix)]

#[path = "../src/mac_instance.rs"]
#[allow(dead_code)]
mod mac_instance;

use std::{
    env, fs,
    os::unix::{
        fs::{symlink, DirBuilderExt, MetadataExt},
        net::UnixListener,
    },
    path::Path,
    process::{self, Command},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

fn wait_for(predicate: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !predicate() {
        assert!(Instant::now() < deadline, "timed out waiting for test peer");
        thread::sleep(Duration::from_millis(3));
    }
}

fn contend(root: &Path) {
    let uid = root.metadata().unwrap().uid();
    let pid = process::id();
    fs::write(root.join(format!("{pid}.ready")), []).unwrap();
    wait_for(|| root.join("go").exists());
    let Some((_guard, listener)) = mac_instance::claim_in(&root.join("instance"), uid).unwrap()
    else {
        return;
    };
    fs::write(root.join(format!("{pid}.owner")), []).unwrap();
    // Simulate a slow startup. Only start processing notifications once the
    // other three contenders have exited and the parent has launched again.
    wait_for(|| root.join("setup_done").exists());
    let (tx, rx) = mpsc::channel();
    mac_instance::listen(listener, move || tx.send(()).is_ok()).unwrap();
    for _ in 0..4 {
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
    }
    // Skip destructors as on abrupt exit. Recovery must not need a cleanup hook.
    process::exit(0);
}

#[test]
fn concurrent_cold_launch() {
    if let Some(root) = env::var_os("HUB_TEST_CHILD_DIR") {
        return contend(Path::new(&root));
    }
    let rounds = env::var("HUB_TEST_ROUNDS").map_or(5, |n| n.parse::<usize>().unwrap());
    assert!(rounds > 0);
    for round in 1..=rounds {
        let temp = tempfile::tempdir_in("/tmp").unwrap();
        let root = temp.path();
        let dir = root.join("instance");
        let uid = root.metadata().unwrap().uid();
        let mut peers: Vec<_> = (0..4)
            .map(|_| {
                Command::new(env::current_exe().unwrap())
                    .args(["--exact", "concurrent_cold_launch", "--quiet"])
                    .env("HUB_TEST_CHILD_DIR", root)
                    .stdout(process::Stdio::null())
                    .spawn()
                    .unwrap()
            })
            .collect();
        let ids: Vec<_> = peers.iter().map(|p| p.id()).collect();
        wait_for(|| {
            ids.iter()
                .all(|id| root.join(format!("{id}.ready")).exists())
        });
        fs::write(root.join("go"), []).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while peers
            .iter_mut()
            .filter_map(|p| p.try_wait().unwrap())
            .count()
            < 3
        {
            assert!(
                Instant::now() < deadline,
                "more than one owner, pids={ids:?}"
            );
            thread::sleep(Duration::from_millis(5));
        }
        wait_for(|| {
            ids.iter()
                .any(|id| root.join(format!("{id}.owner")).exists())
        });
        let owners: Vec<_> = ids
            .iter()
            .filter(|id| root.join(format!("{id}.owner")).exists())
            .collect();
        assert_eq!(owners.len(), 1);
        assert!(mac_instance::claim_in(&dir, uid).unwrap().is_none());
        fs::write(root.join("setup_done"), []).unwrap();
        for p in &mut peers {
            assert!(p.wait().unwrap().success());
        }
        assert!(dir.join("reopen.sock").exists());
        assert!(mac_instance::claim_in(&dir, uid).unwrap().is_some());
        eprintln!(
            "round={round} cold={ids:?} owner={} peers_exited=3 queued_reopens=4 restart=ok",
            owners[0]
        );
    }
}

#[test]
fn waiting_peer_never_takes_over_a_locked_directory() {
    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let uid = temp.path().metadata().unwrap().uid();
    let dir = temp.path().join("instance");
    fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let file = fs::File::open(&dir).unwrap();
    file.lock().unwrap();
    let socket = dir.join("reopen.sock");
    let delayed = thread::spawn(move || {
        thread::sleep(Duration::from_millis(125));
        UnixListener::bind(socket).unwrap()
    });
    assert!(mac_instance::claim_in(&dir, uid).unwrap().is_none());
    let listener = delayed.join().unwrap();
    listener.set_nonblocking(true).unwrap();
    listener.accept().unwrap();
}

#[test]
fn deleting_a_file_cannot_replace_the_owner() {
    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let dir = temp.path().join("instance");
    let uid = temp.path().metadata().unwrap().uid();
    let (_guard, listener) = mac_instance::claim_in(&dir, uid).unwrap().unwrap();
    let old = dir.join("owner.lock");
    if !old.exists() {
        fs::write(&old, []).unwrap();
    }
    fs::remove_file(old).unwrap();
    assert!(mac_instance::claim_in(&dir, uid).unwrap().is_none());
    listener.set_nonblocking(true).unwrap();
    listener.accept().unwrap();
}

#[test]
fn successor_can_start_before_old_listener_is_dropped() {
    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let dir = temp.path().join("instance");
    let uid = temp.path().metadata().unwrap().uid();
    let (guard, old_listener) = mac_instance::claim_in(&dir, uid).unwrap().unwrap();
    let inherited = guard.duplicate_for_test();
    guard.release().unwrap();
    let (_guard, new_listener) = mac_instance::claim_in(&dir, uid).unwrap().unwrap();
    assert!(mac_instance::claim_in(&dir, uid).unwrap().is_none());
    new_listener.set_nonblocking(true).unwrap();
    new_listener.accept().unwrap();
    drop(old_listener);
    drop(inherited);
}

#[test]
fn lost_socket_recovers_without_removing_a_replacement_file() {
    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let dir = temp.path().join("instance");
    let uid = temp.path().metadata().unwrap().uid();
    let (guard, listener) = mac_instance::claim_in(&dir, uid).unwrap().unwrap();
    let path = dir.join("reopen.sock");
    fs::remove_file(&path).unwrap();
    fs::write(&path, b"keep me").unwrap();
    let (tx, rx) = mpsc::channel();
    mac_instance::listen(listener, move || tx.send(()).is_ok()).unwrap();
    thread::sleep(Duration::from_millis(650));
    assert_eq!(fs::read(&path).unwrap(), b"keep me");
    fs::remove_file(&path).unwrap();
    assert!(mac_instance::claim_in(&dir, uid).unwrap().is_none());
    rx.recv_timeout(Duration::from_secs(2)).unwrap();
    guard.release().unwrap();
    fs::remove_file(&path).unwrap();
    thread::sleep(Duration::from_millis(650));
    assert!(!path.exists());
}

#[test]
fn unexpected_files_are_never_replaced() {
    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let root = temp.path();
    let uid = root.metadata().unwrap().uid();
    let dir = root.join("instance");
    fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let link = root.join("link");
    symlink(&dir, &link).unwrap();
    assert!(mac_instance::claim_in(&link, uid).is_err());
    let other = dir.join("reopen.sock");
    fs::write(&other, "preserve").unwrap();
    assert!(mac_instance::claim_in(&dir, uid).is_err());
    assert_eq!(fs::read_to_string(other).unwrap(), "preserve");
}

#[test]
fn two_private_roots_are_isolated_and_foreign_owner_is_rejected() {
    let root = tempfile::tempdir_in("/tmp").unwrap();
    let uid = root.path().metadata().unwrap().uid();
    let a = root.path().join("a");
    let b = root.path().join("b");
    let (_guard_a, listener_a) = mac_instance::claim_in(&a, uid).unwrap().unwrap();
    let (_guard_b, listener_b) = mac_instance::claim_in(&b, uid).unwrap().unwrap();
    assert!(matches!(
        mac_instance::claim_in(&a, uid.wrapping_add(1)),
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied
    ));
    listener_a.set_nonblocking(true).unwrap();
    listener_b.set_nonblocking(true).unwrap();
    assert!(mac_instance::claim_in(&a, uid).unwrap().is_none());
    listener_a.accept().unwrap();
    assert!(matches!(listener_b.accept(), Err(err) if err.kind() == std::io::ErrorKind::WouldBlock));
    assert!(mac_instance::claim_in(&b, uid).unwrap().is_none());
    listener_b.accept().unwrap();
    assert!(matches!(listener_a.accept(), Err(err) if err.kind() == std::io::ErrorKind::WouldBlock));
}
