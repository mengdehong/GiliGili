use std::{
    fs,
    future::Future,
    net::TcpListener,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    task::{Context, Waker},
    thread,
    time::{Duration, Instant},
};

use app_core::{
    feed::preferences::FeedPrefs,
    network::{Priority, ProxyMode},
    snapshots::SnapshotLoad,
    updates::{PackageKind, UpdateChannel, UpdatePlatform},
};
use futures_executor::block_on;
use mobile_client::{Client, catalog::Home, preferences::Preferences, snapshots};

#[test]
fn check_update_and_saturated_foreground_never_starve_local_reads() -> Result<(), String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    let stop = Arc::new(AtomicBool::new(false));
    let stop_accept = stop.clone();
    let accepted = Arc::new(AtomicUsize::new(0));
    let accepted_clone = accepted.clone();
    thread::spawn(move || {
        let mut held = Vec::new();
        let _ = listener.set_nonblocking(true);
        while !stop_accept.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    accepted_clone.fetch_add(1, Ordering::Relaxed);
                    held.push(stream);
                }
                Err(_) => thread::sleep(Duration::from_millis(5)),
            }
        }
    });

    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let files = dir.path().join("files");
    let cache = dir.path().join("cache");
    fs::create_dir_all(&files).map_err(|e| e.to_string())?;
    fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
    mobile_client::set_roots(files.clone(), cache.clone()).map_err(|e| e.to_string())?;

    let mut prefs = Preferences::default();
    let proxy = format!("http://{addr}")
        .parse()
        .map_err(|e: &str| e.to_owned())?;
    prefs.network.proxy = ProxyMode::Manual(proxy);
    let doc = serde_json::to_value(&prefs).map_err(|e| e.to_string())?;
    storage::settings::save(&doc).map_err(|e| e.to_string())?;

    let client = block_on(Client::open(files, cache, false)).map_err(|e| e.to_string())?;

    let update_client = client.clone();
    thread::spawn(move || {
        let _ = block_on(update_client.check_update(
            "0.1.0".into(),
            UpdatePlatform::Android,
            UpdateChannel::Stable,
            Some(PackageKind::AndroidArm64Apk),
        ));
    });
    for _ in 0..200 {
        if accepted.load(Ordering::Relaxed) > 0 {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(accepted.load(Ordering::Relaxed) > 0);

    let (started1_tx, started1_rx) = async_channel::bounded::<()>(1);
    let (release1_tx, release1_rx) = async_channel::bounded::<()>(1);
    let c1 = client.clone();
    let b1 = thread::spawn(move || {
        let _ = block_on(c1.read(Priority::Interactive, move |_| {
            let _ = started1_tx.send_blocking(());
            let _ = release1_rx.recv_blocking();
            Ok(())
        }));
    });
    started1_rx.recv_blocking().map_err(|e| e.to_string())?;

    let (probe_tx, probe_rx) = async_channel::bounded::<Result<(), String>>(1);
    let c_probe = client.clone();
    thread::spawn(move || {
        let res =
            block_on(c_probe.read(Priority::Interactive, |_| Ok(()))).map_err(|e| e.to_string());
        let _ = probe_tx.send_blocking(res);
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Ok(res) = probe_rx.try_recv() {
            res?;
            break;
        }
        if Instant::now() >= deadline {
            let _ = release1_tx.send_blocking(());
            let _ = b1.join();
            return Err("check_update starved foreground worker".into());
        }
        thread::sleep(Duration::from_millis(5));
    }

    let (started2_tx, started2_rx) = async_channel::bounded::<()>(1);
    let (release2_tx, release2_rx) = async_channel::bounded::<()>(1);
    let c2 = client.clone();
    let b2 = thread::spawn(move || {
        let _ = block_on(c2.read(Priority::Interactive, move |_| {
            let _ = started2_tx.send_blocking(());
            let _ = release2_rx.recv_blocking();
            Ok(())
        }));
    });
    started2_rx.recv_blocking().map_err(|e| e.to_string())?;

    let (local_tx, local_rx) = async_channel::bounded::<Result<(), String>>(1);
    let c_local = client.clone();
    thread::spawn(move || {
        let fp = FeedPrefs::default();
        let res = block_on(c_local.read_local(move |app| {
            snapshots::open(app, Home::Popular, SnapshotLoad::Open, &fp).map(|_| ())
        }))
        .map_err(|e| e.to_string());
        let _ = local_tx.send_blocking(res);
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Ok(res) = local_rx.try_recv() {
            res?;
            break;
        }
        if Instant::now() >= deadline {
            let _ = release1_tx.send_blocking(());
            let _ = release2_tx.send_blocking(());
            let _ = b1.join();
            let _ = b2.join();
            return Err("saturated foreground workers starved read_local".into());
        }
        thread::sleep(Duration::from_millis(5));
    }

    let (l1_started_tx, l1_started_rx) = async_channel::bounded::<()>(1);
    let (l1_release_tx, l1_release_rx) = async_channel::bounded::<()>(1);
    let (l2_started_tx, l2_started_rx) = async_channel::bounded::<()>(1);
    let (l2_release_tx, l2_release_rx) = async_channel::bounded::<()>(1);
    let cl1 = client.clone();
    let lb1 = thread::spawn(move || {
        let _ = block_on(cl1.read_local(move |_| {
            let _ = l1_started_tx.send_blocking(());
            let _ = l1_release_rx.recv_blocking();
            Ok(())
        }));
    });
    let cl2 = client.clone();
    let lb2 = thread::spawn(move || {
        let _ = block_on(cl2.read_local(move |_| {
            let _ = l2_started_tx.send_blocking(());
            let _ = l2_release_rx.recv_blocking();
            Ok(())
        }));
    });
    l1_started_rx.recv_blocking().map_err(|e| e.to_string())?;
    l2_started_rx.recv_blocking().map_err(|e| e.to_string())?;

    let ran_cancelled = Arc::new(AtomicBool::new(false));
    let ran_flag = ran_cancelled.clone();
    let future = client.read_local(move |_| {
        ran_flag.store(true, Ordering::Relaxed);
        Ok(())
    });
    {
        let mut pinned = Box::pin(future);
        let mut cx = Context::from_waker(Waker::noop());
        let _ = pinned.as_mut().poll(&mut cx);
    }
    let _ = l1_release_tx.send_blocking(());
    let _ = l2_release_tx.send_blocking(());
    let _ = lb1.join();
    let _ = lb2.join();
    let _ = block_on(client.read_local(|_| Ok(())));
    assert!(!ran_cancelled.load(Ordering::Relaxed));

    let _ = release1_tx.send_blocking(());
    let _ = release2_tx.send_blocking(());
    let _ = b1.join();
    let _ = b2.join();
    stop.store(true, Ordering::Relaxed);
    Ok(())
}
