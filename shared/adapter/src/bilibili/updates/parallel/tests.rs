use std::{
    cell::Cell,
    io::{BufRead, BufReader},
    net::TcpListener,
    sync::atomic::{AtomicUsize, Ordering},
};

use super::*;
use super::super::{component_package, download_package, package_sources, tests::with_staging};

fn download_source(
    package: &Package,
    cache: &Cache,
    output: &mut File,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(DownloadProgress),
    open: impl Fn(Option<&str>, Duration) -> Result<Response, String> + Send + Sync + 'static,
) -> Result<DownloadOutcome, String> {
    download_package(
        &[Source::GitHub(package.url.clone())],
        package,
        cache,
        output,
        cancelled,
        progress,
        move |_, range, timeout| open(range, timeout),
    )
}

fn fixture() -> (Package, Vec<u8>) {
    let size = PART_SIZE + 17;
    let mut data = vec![42; size as usize];
    data[PART_SIZE as usize..].fill(13);
    let package = Package {
        url: "https://example.com/package".parse().unwrap(),
        size,
        sha256: Sha256::digest(&data).into(),
    };
    (package, data)
}

fn partial(data: &[u8], header: &str) -> Response {
    let range = header.strip_prefix("bytes=").unwrap();
    let (start, end) = range.split_once('-').unwrap();
    let bytes = &data[start.parse::<usize>().unwrap()..=end.parse::<usize>().unwrap()];
    http::Response::builder()
        .status(206)
        .header(header::CONTENT_RANGE, format!("bytes {range}/{}", data.len()))
        .body(bytes.to_vec())
        .unwrap()
        .into()
}

#[test]
fn frontend_packages_recover_when_only_one_release_source_is_available() {
    let (_, bytes) = fixture();
    let digest = format!("{:x}", Sha256::digest(&bytes));
    for (mode, use_r2) in [("tui", true), ("web", false)] {
        let name = format!("giligili-macos-arm64-{mode}.ggf");
        let package = component_package("v1.2.3", &name, bytes.len() as u64, &digest).unwrap();
        let sources = package_sources(&package.url).unwrap();
        assert!(sources.iter().any(|source| matches!(source, Source::Cloudflare(url)
            if url.as_str() == format!("https://download.giligili.wenmou.top/releases/v1.2.3/{name}"))));
        let root = tempfile::tempdir().unwrap();
        let cache = Cache::open(root.path(), &package).unwrap();
        let data = bytes.clone();
        let (result, staged) = with_staging(|output| {
            download_package(
                &sources,
                &package,
                &cache,
                output,
                &|| false,
                &mut |_| {},
                move |source, range, _| {
                    if matches!(
                        (source, use_r2),
                        (Source::Cloudflare(_), true) | (Source::GitHub(_), false)
                    ) {
                        Ok(partial(&data, range.unwrap()))
                    } else {
                        Ok(http::Response::builder().status(404).body("").unwrap().into())
                    }
                },
            )
        });
        assert_eq!(result.unwrap(), DownloadOutcome::Verified);
        assert_eq!(staged, bytes);
        let preview = component_package("v1.2.3-preview.1", &name, bytes.len() as u64, &digest).unwrap();
        assert!(matches!(
            package_sources(&preview.url).unwrap().as_slice(),
            [Source::GitHub(_)]
        ));
    }
}

#[test]
fn ranges_are_written_at_their_offsets_and_only_failed_parts_are_retried() {
    let (package, data) = fixture();
    let attempts = Arc::new(AtomicUsize::new(0));
    let tail = Arc::new(AtomicUsize::new(0));
    let mut received = 0;
    let mut verified = false;
    let (result, staged) = with_staging(|output| {
        let root = tempfile::tempdir().unwrap();
        let cache = Cache::open(root.path(), &package).unwrap();
        let attempts = attempts.clone();
        let tail = tail.clone();
        let data = data.clone();
        download_source(
            &package,
            &cache,
            output,
            &|| false,
            &mut |event| match event {
                DownloadProgress::Downloading { received: next } => {
                    assert!(next > received && next <= package.size);
                    received = next;
                }
                DownloadProgress::Verifying => {
                    assert_eq!(received, package.size);
                    verified = true;
                }
                DownloadProgress::Starting { received } => assert_eq!(received, 0),
            },
            move |range, _| {
                let range = range.unwrap();
                if range.starts_with("bytes=0-") {
                    if attempts.fetch_add(1, Ordering::Relaxed) == 0 {
                        return Err("timeout".into());
                    }
                } else {
                    tail.fetch_add(1, Ordering::Relaxed);
                }
                Ok(partial(&data, range))
            },
        )
    });
    assert_eq!(result.unwrap(), DownloadOutcome::Verified);
    assert!(verified);
    assert_eq!(attempts.load(Ordering::Relaxed), 2);
    assert_eq!(tail.load(Ordering::Relaxed), 1);
    assert_eq!(staged, data);
}

#[test]
fn interrupted_response_resumes_at_the_first_unread_byte() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket.set_read_timeout(Some(PART_TIMEOUT)).unwrap();
        let mut reader = BufReader::new(&socket);
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap() > 0 && line != "\r\n" {
            line.clear();
        }
        socket.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-4/5\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhe").unwrap();
    });
    crate::ensure_tls_provider();
    let client = reqwest::blocking::Client::builder().no_proxy().build().unwrap();
    let root = tempfile::tempdir().unwrap();
    let package = Package {
        url: url.parse().unwrap(),
        size: 5,
        sha256: Sha256::digest(b"hello").into(),
    };
    let calls = AtomicUsize::new(0);
    let (result, bytes) = with_staging(|output| {
        let cache = Cache::open(root.path(), &package).unwrap();
        download_source(&package, &cache, output, &|| false, &mut |_| {}, move |range, timeout| {
            let range = range.unwrap();
            if calls.fetch_add(1, Ordering::Relaxed) == 0 {
                assert_eq!(range, "bytes=0-4");
                Ok(client.get(&url).timeout(timeout).send().unwrap())
            } else {
                assert_eq!(range, "bytes=2-4");
                Ok(partial(b"hello", range))
            }
        })
    });
    assert_eq!(result.unwrap(), DownloadOutcome::Verified);
    server.join().unwrap();
    assert_eq!(bytes, b"hello");
}

#[test]
fn only_unsupported_ranges_use_one_full_request() {
    let (package, data) = fixture();
    for unsupported in [true, false] {
        let full = Arc::new(AtomicUsize::new(0));
        let attempts = Arc::new(AtomicUsize::new(0));
        let (result, staged) = with_staging(|output| {
            let root = tempfile::tempdir().unwrap();
            let cache = Cache::open(root.path(), &package).unwrap();
            let attempts = attempts.clone();
            let full = full.clone();
            let data = data.clone();
            download_source(&package, &cache, output, &|| false, &mut |_| {}, move |range, _| {
                if range.is_some() {
                    attempts.fetch_add(1, Ordering::Relaxed);
                    if !unsupported {
                        return Err("timeout".into());
                    }
                    return Ok(http::Response::new("ignored range").into());
                }
                full.fetch_add(1, Ordering::Relaxed);
                Ok(http::Response::new(data.clone()).into())
            })
        });
        if !unsupported {
            assert!(result.is_err());
            assert_eq!(full.load(Ordering::Relaxed), 0);
            assert!(staged.is_empty());
            continue;
        }
        assert_eq!(result.unwrap(), DownloadOutcome::Verified);
        assert_eq!(full.load(Ordering::Relaxed), 1);
        let count = attempts.load(Ordering::Relaxed);
        assert!((1..=2 * ATTEMPTS).contains(&count));
        assert_eq!(count < ATTEMPTS, unsupported);
        assert_eq!(staged, data);
    }
}

#[test]
fn cancellation_stops_parallel_writes_and_never_starts_a_full_download() {
    let (package, data) = fixture();
    let cancelled = Cell::new(false);
    let mut first = 0;
    let (result, _) = with_staging(|output| {
        let root = tempfile::tempdir().unwrap();
        let cache = Cache::open(root.path(), &package).unwrap();
        let data = data.clone();
        download_source(
            &package,
            &cache,
            output,
            &|| cancelled.get(),
            &mut |event| {
                if matches!(event, DownloadProgress::Starting { .. }) {
                    return;
                }
                assert!(!cancelled.replace(true));
                let DownloadProgress::Downloading { received } = event else {
                    panic!()
                };
                first = received;
            },
            move |range, _| Ok(partial(&data, range.unwrap())),
        )
    });
    assert_eq!(result.unwrap(), DownloadOutcome::Cancelled);
    assert!(first > 0 && first <= package.size);
}

#[test]
fn corrupt_mixed_data_is_discarded_before_clean_single_source_recovery() {
    let (package, data) = fixture();
    let root = tempfile::tempdir().unwrap();
    let cache = Cache::open(root.path(), &package).unwrap();
    let sources = [Source::GitHub(package.url.clone()), Source::Orange(package.url.clone())];
    let bytes = data.clone();
    let (result, staged) = with_staging(|output| {
        download_package(
            &sources,
            &package,
            &cache,
            output,
            &|| false,
            &mut |_| {},
            move |source, range, _| {
                let Some(range) = range else {
                    return Ok(http::Response::new(bytes.clone()).into());
                };
                let mut data = bytes.clone();
                if matches!(source, Source::GitHub(_)) {
                    data[0] ^= 1;
                }
                Ok(partial(&data, range))
            },
        )
    });
    assert_eq!(result.unwrap(), DownloadOutcome::Verified);
    assert_eq!(staged, data);
    assert!(!cache.part(0).exists());
}

#[test]
fn reopened_cache_skips_complete_parts_and_resumes_partial_parts() {
    let (package, data) = fixture();
    let root = tempfile::tempdir().unwrap();
    {
        let cache = Cache::open(root.path(), &package).unwrap();
        fs::write(cache.part(0), &data[..73]).unwrap();
        fs::write(cache.part(PART_SIZE), &data[PART_SIZE as usize..]).unwrap();
    }
    let cache = Cache::open(root.path(), &package).unwrap();
    let mut events = Vec::new();
    let (result, staged) = with_staging(|output| {
        let data = data.clone();
        download_source(
            &package,
            &cache,
            output,
            &|| false,
            &mut |event| events.push(event),
            move |range, _| {
                let expected = format!("bytes=73-{}", PART_SIZE - 1);
                assert_eq!(range, Some(expected.as_str()));
                Ok(partial(&data, range.unwrap()))
            },
        )
    });
    assert_eq!(events[0], DownloadProgress::Starting { received: 90 });
    assert_eq!(result.unwrap(), DownloadOutcome::Verified);
    assert_eq!(staged, data);
    drop(cache);
    let mut different = package;
    different.sha256[0] ^= 1;
    let fresh = Cache::open(root.path(), &different).unwrap();
    assert!(!fresh.part(0).exists());
}

#[test]
fn rate_limited_source_leaves_cached_bytes_for_the_next_source() {
    let (package, data) = fixture();
    let root = tempfile::tempdir().unwrap();
    let cache = Cache::open(root.path(), &package).unwrap();
    fs::write(cache.part(0), &data[..PART_SIZE as usize]).unwrap();
    let sources = [
        super::super::Source::GitHub(package.url.clone()),
        super::super::Source::Cloudflare(package.url.clone()),
    ];
    let mut events = Vec::new();
    let (result, staged) = with_staging(|output| {
        let bytes = data.clone();
        download_package(
            &sources,
            &package,
            &cache,
            output,
            &|| false,
            &mut |event| events.push(event),
            move |source, range, _| {
                let range = range.unwrap();
                assert!(range.starts_with(&format!("bytes={PART_SIZE}-")));
                if matches!(source, Source::GitHub(_)) {
                    return Ok(http::Response::builder()
                        .status(429)
                        .header(header::RETRY_AFTER, "60")
                        .body("")
                        .unwrap()
                        .into());
                }
                Ok(partial(&bytes, range))
            },
        )
    });
    assert_eq!(result.unwrap(), DownloadOutcome::Verified);
    assert!(!events.contains(&DownloadProgress::Starting { received: 0 }));
    assert_eq!(staged, data);
}

#[test]
fn concurrency_recovers_gradually_and_stays_bounded() {
    let mut window = Window { limit: 4, successes: 0 };
    window.record(false);
    assert_eq!(window.limit, 2);
    window.record(true);
    assert_eq!(window.limit, 2);
    window.record(true);
    assert_eq!(window.limit, 3);
    for _ in 0..100 {
        window.record(true);
    }
    assert_eq!(window.limit, WORKERS);
    for _ in 0..10 {
        window.record(false);
    }
    assert_eq!(window.limit, 1);
}

#[test]
fn retry_after_delays_the_next_range_request() {
    let (package, data) = fixture();
    let root = tempfile::tempdir().unwrap();
    let cache = Cache::open(root.path(), &package).unwrap();
    fs::write(cache.part(0), &data[..PART_SIZE as usize]).unwrap();
    let bytes = data.clone();
    let limited = std::sync::OnceLock::new();
    let (result, staged) = with_staging(|output| {
        download_source(&package, &cache, output, &|| false, &mut |_| {}, move |range, _| {
            if limited.set(Instant::now()).is_ok() {
                return Ok(http::Response::builder()
                    .status(429)
                    .header(header::RETRY_AFTER, "1")
                    .body("")
                    .unwrap()
                    .into());
            }
            assert!(limited.get().unwrap().elapsed() >= retry_wait(Duration::from_secs(1)));
            Ok(partial(&bytes, range.unwrap()))
        })
    });
    assert_eq!(result.unwrap(), DownloadOutcome::Verified);
    assert_eq!(staged, data);
}

#[test]
fn idle_source_finishes_a_stalled_tail_without_waiting_for_the_first_reader() {
    let (package, data) = fixture();
    let root = tempfile::tempdir().unwrap();
    let cache = Cache::open(root.path(), &package).unwrap();
    let sources = [Source::GitHub(package.url.clone()), Source::Orange(package.url.clone())];
    let (release, blocked) = mpsc::channel();
    let blocked = std::sync::Mutex::new(blocked);
    let (started, requests) = mpsc::channel();
    let bytes = data.clone();
    let mut received = 0;
    let (result, staged) = with_staging(|output| {
        download_package(
            &sources,
            &package,
            &cache,
            output,
            &|| false,
            &mut |event| {
                if let DownloadProgress::Downloading { received: next } = event {
                    assert!(next > received && next <= package.size);
                    received = next;
                }
            },
            move |source, range, _| {
                let range = range.unwrap();
                let slow = matches!(source, Source::GitHub(_));
                started.send((slow, range.to_owned())).unwrap();
                if slow {
                    let _ = blocked.lock().unwrap().recv_timeout(Duration::from_secs(5));
                }
                Ok(partial(&bytes, range))
            },
        )
    });
    release.send(()).unwrap();
    assert_eq!(result.unwrap(), DownloadOutcome::Verified);
    assert_eq!(staged, data);
    assert_eq!(received, package.size);
    let requests: Vec<_> = requests.try_iter().collect();
    let first = format!("bytes=0-{}", PART_SIZE - 1);
    assert!(requests.contains(&(true, first.clone())));
    assert!(requests.contains(&(false, first)));
    assert_eq!(requests.len(), 3);
}

#[test]
fn invalid_ranges_and_unsupported_sources_do_not_force_a_full_download() {
    let (package, data) = fixture();
    let root = tempfile::tempdir().unwrap();
    let cache = Cache::open(root.path(), &package).unwrap();
    let sources = [
        Source::GitHub(package.url.clone()),
        Source::Cloudflare(package.url.clone()),
        Source::Orange(package.url.clone()),
    ];
    let bytes = data.clone();
    let (result, staged) = with_staging(|output| {
        download_package(
            &sources,
            &package,
            &cache,
            output,
            &|| false,
            &mut |_| {},
            move |source, range, _| {
                let range = range.unwrap();
                match source {
                    Source::GitHub(_) => Ok(http::Response::new("ignored range").into()),
                    Source::Cloudflare(_) => Ok(partial(&bytes, "bytes=0-1")),
                    Source::Orange(_) => Ok(partial(&bytes, range)),
                }
            },
        )
    });
    assert_eq!(result.unwrap(), DownloadOutcome::Verified);
    assert_eq!(staged, data);
}

#[test]
fn raced_part_returns_to_pending_and_can_be_raced_again_after_all_active_lanes_fail() {
    let t0 = Instant::now();
    let mut parts = vec![Part {
        path: PathBuf::new(),
        range: 0..100,
        file: None,
        state: PartState::Pending,
        complete: Arc::default(),
    }];
    let mut lanes = (0..4).map(|_| Lane::new(t0)).collect::<Vec<_>>();

    assert_eq!(assignment(&lanes, &parts, t0), Some((0, 0)));
    parts[0].state.assign(0, t0);
    lanes[0].active += 1;

    let t1 = t0 + RACE_AFTER;
    assert_eq!(assignment(&lanes, &parts, t1), Some((1, 0)));
    parts[0].state.assign(1, t1);
    lanes[1].active += 1;
    assert!(matches!(parts[0].state, PartState::Raced { .. }));
    assert_eq!(assignment(&lanes, &parts, t1 + RACE_AFTER), None);

    parts[0].state.release(0, t1 + Duration::from_millis(10));
    lanes[0].active -= 1;
    lanes[0].mark_failed("a", "err");
    parts[0].state.release(1, t1 + Duration::from_millis(20));
    lanes[1].active -= 1;
    lanes[1].mark_failed("b", "err");
    assert!(parts[0].state.is_pending());

    let t2 = t1 + Duration::from_millis(30);
    assert_eq!(assignment(&lanes, &parts, t2), Some((2, 0)));
    parts[0].state.assign(2, t2);
    lanes[2].active += 1;

    let t3 = t2 + RACE_AFTER;
    assert_eq!(assignment(&lanes, &parts, t3), Some((3, 0)));
    parts[0].state.assign(3, t3);
    assert!(matches!(parts[0].state, PartState::Raced { .. }));
}

#[test]
fn cancellation_during_retry_backoff_exits_promptly_without_deadlock() {
    let (package, _data) = fixture();
    let root = tempfile::tempdir().unwrap();
    let cache = Cache::open(root.path(), &package).unwrap();
    let cancelled = Arc::new(AtomicBool::new(false));
    let cancel_flag = cancelled.clone();
    let started = Instant::now();
    let (result, _) = with_staging(|output| {
        let flag = cancel_flag.clone();
        download_source(
            &package,
            &cache,
            output,
            &|| cancelled.load(Ordering::Relaxed),
            &mut |_| {},
            move |_range, _| {
                flag.store(true, Ordering::Relaxed);
                Ok(http::Response::builder()
                    .status(429)
                    .header(header::RETRY_AFTER, "20")
                    .body("")
                    .unwrap()
                    .into())
            },
        )
    });
    assert_eq!(result.unwrap(), DownloadOutcome::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn anomalous_offsets_and_empty_ranges_do_not_panic() {
    let dir = tempfile::tempdir().unwrap();
    let mut part = Part {
        path: dir.path().join("part"),
        range: 10..20,
        file: None,
        state: PartState::Pending,
        complete: Arc::default(),
    };
    assert_eq!(part.append(25, b"ahead").unwrap(), 0);
    assert_eq!(part.range, 10..20);

    let outcome = fetch_part(0..0, 0, |_| unreachable!(), |_, _| true);
    assert!(matches!(outcome, Attempt::Complete));
}

mod property_tests {
    use super::*;
    use proptest::prelude::*;

    #[derive(Clone, Debug)]
    enum SchedOp {
        Advance(u64),
        Schedule,
        Finish { slot: usize, outcome: FinishOutcome },
    }

    #[derive(Clone, Debug)]
    enum FinishOutcome {
        Complete,
        Superseded,
        Unsupported,
        Failed,
        Retry(Option<u64>),
    }

    fn sched_op_strategy() -> impl Strategy<Value = SchedOp> {
        let outcome = prop_oneof![
            Just(FinishOutcome::Complete),
            Just(FinishOutcome::Superseded),
            Just(FinishOutcome::Unsupported),
            Just(FinishOutcome::Failed),
            prop::option::of(prop_oneof![0u64..=100, Just(31_000u64)]).prop_map(FinishOutcome::Retry),
        ];
        prop_oneof![
            (0u64..=120).prop_map(SchedOp::Advance),
            Just(SchedOp::Schedule),
            (0usize..16, outcome).prop_map(|(slot, outcome)| SchedOp::Finish { slot, outcome }),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 128,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn window_aimd_stays_within_bounds_and_adjusts_deterministically(
            initial_limit in 1usize..=WORKERS,
            outcomes in prop::collection::vec(any::<bool>(), 1..=80),
        ) {
            let mut window = Window { limit: initial_limit, successes: 0 };
            for success in outcomes {
                let prev_limit = window.limit;
                let prev_successes = window.successes;
                window.record(success);
                prop_assert!((1..=WORKERS).contains(&window.limit));
                prop_assert!(window.successes < window.limit);
                if !success {
                    prop_assert_eq!(window.limit, (prev_limit / 2).max(1));
                    prop_assert_eq!(window.successes, 0);
                } else if prev_successes + 1 >= prev_limit {
                    prop_assert_eq!(window.limit, (prev_limit + 1).min(WORKERS));
                    prop_assert_eq!(window.successes, 0);
                } else {
                    prop_assert_eq!(window.limit, prev_limit);
                    prop_assert_eq!(window.successes, prev_successes + 1);
                }
            }
        }

        #[test]
        fn pure_instant_scheduler_preserves_lane_and_part_invariants(
            num_lanes in 1usize..=4,
            num_parts in 1usize..=6,
            ops in prop::collection::vec(sched_op_strategy(), 1..=40),
        ) {
            let mut now = Instant::now();
            let mut lanes: Vec<_> = (0..num_lanes).map(|_| Lane::new(now)).collect();
            let mut parts: Vec<_> = (0..num_parts)
                .map(|i| Part {
                    path: PathBuf::new(),
                    range: (i as u64 * 100)..((i as u64 + 1) * 100),
                    file: None,
                    state: PartState::Pending,
                    complete: Arc::default(),
                })
                .collect();
            let mut in_flight: Vec<(usize, usize)> = Vec::new();
            let mut terminal_lanes = vec![false; num_lanes];

            for op in ops {
                match op {
                    SchedOp::Advance(dt_ms) => {
                        now += Duration::from_millis(dt_ms);
                    }
                    SchedOp::Schedule => {
                        let decision = assignment(&lanes, &parts, now);
                        let has_pending = parts.iter().any(|p| p.state.is_pending());
                        if let Some((lane_idx, part_idx)) = decision {
                            prop_assert!(lanes[lane_idx].can_schedule(now));
                            prop_assert!(!terminal_lanes[lane_idx]);
                            if has_pending {
                                prop_assert!(parts[part_idx].state.is_pending());
                            } else {
                                prop_assert!(parts[part_idx].state.can_race(lane_idx, now));
                            }
                            for (other_idx, other) in lanes.iter().enumerate() {
                                if other.can_schedule(now)
                                    && (has_pending
                                        || parts.iter().any(|p| p.state.can_race(other_idx, now)))
                                {
                                    prop_assert!(lanes[lane_idx].active <= other.active);
                                }
                            }
                            parts[part_idx].state.assign(lane_idx, now);
                            lanes[lane_idx].active += 1;
                            in_flight.push((lane_idx, part_idx));
                        } else {
                            for (lane_idx, lane) in lanes.iter().enumerate() {
                                if lane.can_schedule(now) {
                                    prop_assert!(!has_pending);
                                    for part in &parts {
                                        prop_assert!(!part.state.can_race(lane_idx, now));
                                    }
                                }
                            }
                        }
                    }
                    SchedOp::Finish { slot, outcome } => {
                        if in_flight.is_empty() {
                            continue;
                        }
                        let idx = slot % in_flight.len();
                        let (lane_idx, part_idx) = in_flight.remove(idx);
                        parts[part_idx].state.release(lane_idx, now);
                        lanes[lane_idx].active = lanes[lane_idx].active.saturating_sub(1);
                        match outcome {
                            FinishOutcome::Complete => {
                                parts[part_idx].state = PartState::Complete;
                                lanes[lane_idx].record_complete();
                            }
                            FinishOutcome::Superseded => {}
                            FinishOutcome::Unsupported => {
                                lanes[lane_idx].mark_unsupported();
                                terminal_lanes[lane_idx] = true;
                            }
                            FinishOutcome::Failed => {
                                lanes[lane_idx].mark_failed("src", "err");
                                terminal_lanes[lane_idx] = true;
                            }
                            FinishOutcome::Retry(delay_ms) => {
                                let delay = delay_ms.map(Duration::from_millis);
                                lanes[lane_idx].retry("src", delay, now);
                                if !lanes[lane_idx].is_available() {
                                    terminal_lanes[lane_idx] = true;
                                } else {
                                    prop_assert!(!lanes[lane_idx].can_schedule(now));
                                }
                            }
                        }
                    }
                }

                for (i, lane) in lanes.iter().enumerate() {
                    let expected_active = in_flight.iter().filter(|&&(l, _)| l == i).count();
                    prop_assert_eq!(lane.active, expected_active);
                    if terminal_lanes[i] {
                        prop_assert!(!lane.is_available());
                        prop_assert!(!lane.can_schedule(now));
                    }
                }

                for (j, part) in parts.iter().enumerate() {
                    if matches!(part.state, PartState::Complete) {
                        continue;
                    }
                    let mut expected: Vec<_> = in_flight
                        .iter()
                        .filter_map(|&(l, p)| (p == j).then_some(l))
                        .collect();
                    expected.sort_unstable();
                    let mut actual = match &part.state {
                        PartState::Pending => Vec::new(),
                        PartState::Downloading { lane, .. } => vec![*lane],
                        PartState::Raced { lanes } => lanes.clone(),
                        PartState::Complete => unreachable!(),
                    };
                    actual.sort_unstable();
                    prop_assert_eq!(actual, expected);
                }
            }
        }
    }
}
