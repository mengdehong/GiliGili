catalog! {
    HOME, 260, ["iconoir/home-simple.svg"] => [
        track(r#"<path d="M17 21H7a4 4 0 0 1-4-4v-6.3a4 4 0 0 1 1.94-3.43l5-3.03a4 4 0 0 1 4.12 0l5 3.03A4 4 0 0 1 21 10.7V17a4 4 0 0 1-4 4Z"/>"#, [12., 21.], Out,
            &[at(0), at(25).scale(1.04, 0.92), at(55).scale(0.98, 1.05), at(82).scale(1.01, 0.995), at(100)]),
        track(r#"<path d="M9 16.6h6"/>"#, [12., 16.6], Out,
            &[at(0), at(28).scale(0.23, 1.), at(68).scale(1.22, 1.), at(100)]),
    ];
    ACTIVITY, 310, ["iconoir/activity.svg"] => [
        fixed(r#"<path d="M2.2 12H6.3M17.7 12h4.1"/>"#),
        track(r#"<path d="M6.3 12l3-8.3 5.4 16.6 3-8.3"/>"#, [12., 12.], Linear,
            &[at(0), at(16).scale(1., 0.22).fade(0.25), at(52).scale(1., 1.12), at(92), at(100)]),
        track(r#"<circle cx="2.2" cy="12" r="1.28" fill="currentColor" stroke="none"/>"#, [12., 12.], Linear,
            &[at(0).fade(0.), at(4), at(16).shift(4.1, 0.), at(33).shift(7.1, -8.3), at(66).shift(12.5, 8.3), at(84).shift(15.5, 0.), at(98).shift(19.6, 0.).fade(0.), at(100).fade(0.)]),
    ];
    LIVE, 320, ["iconoir/antenna-signal.svg"] => [
        fixed(r#"<path d="M12 12v9M8.8 21h6.4"/>"#),
        track(r#"<circle cx="12" cy="10" r="1.92" fill="currentColor" stroke="none"/>"#, [12., 10.], Out,
            &[at(0), at(22).scale(1.42, 1.42), at(46).scale(0.92, 0.92), at(100)]),
        track(r#"<path d="M8.38 6.38a5.12 5.12 0 0 0 0 7.24m7.24 0a5.12 5.12 0 0 0 0-7.24"/>"#, [12., 10.], Out,
            &[at(0), at(14).scale(0.72, 0.72).fade(0.22), at(53).scale(1.09, 1.09), at(100)]),
        track(r#"<path d="M5.53 3.53a9.15 9.15 0 0 0 0 12.94m12.94 0a9.15 9.15 0 0 0 0-12.94"/>"#, [12., 10.], Out,
            &[at(0), at(34).scale(0.72, 0.72).fade(0.22), at(73).scale(1.09, 1.09), at(100)]),
    ];
    ANIME, 340, ["iconoir/tv.svg"] => [
        fixed(r#"<rect x="2.5" y="7.2" width="19" height="13.8" rx="3.4"/>"#),
        track(r#"<path d="M8.2 2.9 12 6.9l3.8-4"/>"#, [12., 7.2], Out,
            &[at(0), at(26).turn(18.), at(52).turn(-11.), at(80).turn(5.), at(100)]),
        track(r#"<path d="M8.6 12.9v2.6M15.4 12.9v2.6" stroke-width="2.1"/>"#, [12., 14.2], Out,
            &[at(0), at(31), at(46).scale(1., 0.17), at(53).scale(1., 0.17), at(72).scale(1., 1.12), at(100)]),
    ];
    FILM, 300, ["iconoir/cinema-old.svg"] => [
        fixed(r#"<circle cx="12" cy="12" r="9.5"/>"#),
        track(r#"<path d="M2.5 12v9.5"/>"#, [2.5, 12.], Out,
            &[at(0), at(30).turn(8.), at(71).turn(-3.), at(100)]),
        track(r#"<circle cx="12" cy="7" r="1.65"/><circle cx="17" cy="12" r="1.65"/><circle cx="12" cy="17" r="1.65"/><circle cx="7" cy="12" r="1.65"/>"#, [12., 12.], Smooth,
            &[at(0), at(86).turn(94.), at(100).turn(90.)]),
    ];
    SEARCH, 300, ["iconoir/search.svg"] => [
        track(r#"<circle cx="10.4" cy="10.4" r="7.2"/><path d="M15.8 15.8 21 21"/>"#, [10., 10.], Out,
            &[at(0), at(33).shift(-1., -0.5).scale(1.05, 1.05), at(64).shift(0.55, -0.8).scale(1.02, 1.02), at(84).shift(0.1, 0.4), at(100)]),
        track(r#"<path d="M6.8 10a3.9 3.9 0 0 1 3.4-3.4" stroke-width="1.3"/>"#, [10.4, 10.4], Out,
            &[at(0).fade(0.), at(23).turn(-26.).fade(0.), at(47), at(82).turn(44.).fade(0.), at(100).fade(0.)]),
    ];
    MESSAGES, 330, ["iconoir/bell.svg"] => [
        track(r#"<path d="M18.1 9a6.1 6.1 0 1 0-12.2 0c0 4.9-1.5 6-2.4 7.55q-.57 1.05.72 1.05h15.56q1.29 0 .72-1.05C19.6 15 18.1 13.9 18.1 9Z"/>"#, [12., 3.], Out,
            &[at(0), at(15).turn(-10.), at(40).turn(10.), at(63).turn(-5.), at(82).turn(2.), at(100)]),
        track(r#"<path d="M10.25 20.4Q12 22.5 13.75 20.4"/>"#, [12., 18.], Out,
            &[at(0), at(19).shift(-1., 0.), at(46).shift(1.45, 0.), at(71).shift(-0.9, 0.), at(100)]),
    ];
    PROFILE, 280, ["iconoir/user-circle.svg"] => [
        fixed(r#"<circle cx="12" cy="12" r="9.6"/>"#),
        track(r#"<circle cx="12" cy="9.25" r="2.92"/>"#, [12., 12.], Out,
            &[at(0), at(28).shift(-1., -0.75), at(58).shift(-0.85, 0.25), at(83).shift(0.25, -0.1), at(100)]),
        track(r#"<path d="M5.82 19.3c.5-3.48 2.59-5.05 6.18-5.05s5.68 1.57 6.18 5.05"/>"#, [12., 19.3], Out,
            &[at(0), at(39).scale(0.94, 1.13), at(70).scale(1.02, 0.98), at(100)]),
    ];
    WATCH_LATER, 300, ["custom/watch-later.svg"] => [
        track(r#"<path d="M19.24 15.85A8.2 8.2 0 1 1 20.2 12"/><path d="M18.3 10.1 20.2 12.2 22.1 10.1"/>"#, [12., 12.], Out,
            &[at(0), at(38).turn(11.), at(72).turn(-3.), at(100)]),
        track(r#"<path d="M12 7.8V12l2.8 1.8"/>"#, [12., 12.], Out,
            &[at(0), at(42).turn(72.), at(81).turn(-5.), at(100)]),
    ];
    FAVORITES, 320, ["iconoir/star.svg"] => [
        track(r#"<path d="M11.2 3.45q.8-1.65 1.6 0l2.65 5.05 5.5.86q1.52.22.42 1.36l-4.03 4 .9 5.48q.24 1.52-1.1.84L12 18.49l-5.14 2.55q-1.34.68-1.10-.84l.9-5.48-4.03-4q-1.1-1.14.42-1.36l5.5-.86Z"/>"#, [12., 12.], Out,
            &[at(0), at(18).turn(-7.).scale(0.85, 0.85), at(49).turn(6.).scale(1.04, 1.04), at(79).turn(-2.).scale(0.98, 0.98), at(100)]),
        track(r#"<path d="M18.95 1.9299999999999997q.2 2.25 2.45 2.45q-2.25 .2 -2.45 2.45q-.2 -2.25 -2.45 -2.45q2.25 -.2 2.45 -2.45" fill="currentColor" stroke="none"/>"#, [18.95, 4.38], Out,
            &[at(0).fade(0.), at(5).scale(0.1, 0.1).fade(0.), at(30).scale(1.18, 1.18), at(52).scale(0.96, 0.96), at(70).turn(60.).scale(0.2, 0.2).fade(0.), at(100).fade(0.)]),
        track(r#"<path d="M21.6 1.0000000000000002q.2 1 1.2 1.2q-1 .2 -1.2 1.2q-.2 -1 -1.2 -1.2q1 -.2 1.2 -1.2" fill="currentColor" stroke="none"/>"#, [21.6, 2.2], Out,
            &[at(0).fade(0.), at(31).scale(0.1, 0.1).fade(0.), at(56).scale(1.18, 1.18), at(78).scale(0.96, 0.96), at(96).turn(60.).scale(0.2, 0.2).fade(0.), at(100).fade(0.)]),
    ];
    HISTORY, 300, ["custom/history.svg"] => [
        track(r#"<path d="M4.76 15.85A8.2 8.2 0 1 0 3.8 12"/><path d="M5.7 10.1 3.8 12.2 1.9 10.1"/>"#, [12., 12.], Out,
            &[at(0), at(38).turn(-11.), at(72).turn(3.), at(100)]),
        track(r#"<path d="M12 7.8V12l2.8 1.8"/>"#, [12., 12.], Out,
            &[at(0), at(42).turn(-72.), at(81).turn(5.), at(100)]),
    ];
    DOWNLOAD, 270, ["iconoir/download.svg"] => [
        track(r#"<path d="M4 17.2V19q0 2 2 2h12q2 0 2-2v-1.8"/>"#, [12., 12.], Out,
            &[at(0), at(47), at(62).shift(0., 0.85), at(82).shift(0., -0.27), at(100)]),
        track(r#"<path d="M12 3v12.2m-4-4 4 4 4-4"/>"#, [12., 12.], Out,
            &[at(0), at(21).shift(0., -1.4), at(54).shift(0., 2.9), at(76).shift(0., -0.5), at(100)]),
    ];
    POPULAR, 320, ["iconoir/fire-flame.svg"] => [
        track(r#"<path d="M11.5 2.3c.9 4.7-7.6 7-7.6 12a8.1 7.45 0 0 0 16.2 0c0-3.65-1.47-6.45-3.32-8.05.24 2-1 3.1-1.72 3.48C15.68 6.2 13.94 3.9 11.5 2.3Z"/>"#, [12., 21.], Out,
            &[at(0), at(35).turn(-6.).scale(1., 0.94), at(68).turn(4.).scale(1., 1.02), at(100)]),
        track(r#"<path d="M12.6 12c.33 2.75-3.35 3.55-3.35 5.77a2.87 2.8 0 0 0 5.74 0c0-2.21-1.05-4.36-2.39-5.77Z" fill="currentColor" stroke="none"/>"#, [12., 20.5], Out,
            &[at(0), at(24).scale(0.93, 0.58), at(60).scale(0.97, 1.2), at(80).scale(1.05, 0.96), at(100)]),
    ];
    RANK, 300, ["iconoir/stats-report.svg"] => [
        track(r#"<rect x="3" y="9.5" width="4.1" height="11" rx="1.15"/>"#, [12., 20.5], Out,
            &[at(0), at(12).scale(1., 0.36), at(58).scale(1., 1.05), at(100)]),
        track(r#"<rect x="10" y="3.6" width="4" height="16.9" rx="1.1"/>"#, [12., 20.5], Out,
            &[at(0), at(30).scale(1., 0.36), at(76).scale(1., 1.05), at(100)]),
        track(r#"<rect x="16.9" y="12.5" width="4.1" height="8" rx="1.1"/>"#, [12., 20.5], Out,
            &[at(0), at(21).scale(1., 0.36), at(67).scale(1., 1.05), at(100)]),
    ];
    CHANNELS, 320, ["iconoir/view-grid.svg"] => [
        track(r#"<rect x="3" y="3" width="7.2" height="7.2" rx="1.8"/>"#, [6.6, 6.6], Out,
            &[at(0), at(1), at(30).scale(0.32, 1.), at(100)]),
        track(r#"<rect x="13.8" y="3" width="7.2" height="7.2" rx="1.8"/>"#, [17.4, 6.6], Out,
            &[at(0), at(12), at(41).scale(0.32, 1.), at(100)]),
        track(r#"<rect x="13.8" y="13.8" width="7.2" height="7.2" rx="1.8"/>"#, [17.4, 17.4], Out,
            &[at(0), at(23), at(52).scale(0.32, 1.), at(100)]),
        track(r#"<rect x="3" y="13.8" width="7.2" height="7.2" rx="1.8"/>"#, [6.6, 17.4], Out,
            &[at(0), at(34), at(63).scale(0.32, 1.), at(100)]),
    ];
    SETTINGS, 250, ["iconoir/settings.svg"] => [
        track(r#"<path d="M19.62 10.4 18.52 7.74 20 6 18 4 16.26 5.48 13.56 4.37 12.94 2H10.98L10.35 4.4 7.7 5.52 6 4 4 6 5.45 7.79 4.37 10.45 2 11V13L4.4 13.66 5.52 16.3 4 18 6 20 7.79 18.54 10.4 19.61 11 22H13L13.6 19.61 16.25 18.52 18 20 20 18 18.52 16.25 19.61 13.6 22 13V11Z"/>"#, [12., 12.], Smooth,
            &[at(0), at(78).turn(48.), at(100).turn(45.)]),
        fixed(r#"<circle cx="12" cy="12" r="3.32"/>"#),
    ];
    PLAY, 230, ["iconoir/play.svg", "iconoir/play-solid.svg"] => [
        track(r#"<path d="M8 4.8Q6 3.65 6 5.95v12.1q0 2.3 2 1.15l10.3-6q2-1.2 0-2.4Z"/>"#, [12., 12.], Out,
            &[at(0), at(19).shift(-1., 0.), at(55).shift(1.8, 0.), at(78).shift(-0.3, 0.), at(100)]),
        track(r#"<path d="M3 10v4"/>"#, [3., 12.], Out,
            &[at(0).fade(0.), at(16).scale(0.3, 0.3).fade(0.), at(39), at(77).shift(-1., 0.).fade(0.), at(100).fade(0.)]),
    ];
    PAUSE, 230, ["iconoir/pause.svg", "iconoir/pause-solid.svg"] => [
        track(r#"<rect x="5" y="4.5" width="4.5" height="15" rx="1.4"/>"#, [12., 12.], Out,
            &[at(0), at(39).shift(2.25, 0.), at(75).shift(-0.45, 0.), at(100)]),
        track(r#"<rect x="14.5" y="4.5" width="4.5" height="15" rx="1.4"/>"#, [12., 12.], Out,
            &[at(0), at(39).shift(-2.25, 0.), at(75).shift(0.45, 0.), at(100)]),
    ];
    PREVIOUS, 230, ["iconoir/skip-prev.svg"] => [
        track(r#"<path d="M17.35 5.1Q19 4 19 6.15v11.7q0 2.15-1.65 1.05L9.6 13q-1.3-1 0-2Z"/>"#, [12., 12.], Out,
            &[at(0), at(20).shift(0.84, 0.), at(48).shift(-2.15, 0.), at(74).shift(0.37, 0.), at(100)]),
        track(r#"<path d="M5.35 5v14"/>"#, [12., 12.], Out,
            &[at(0), at(41), at(57).shift(-0.98, 0.), at(78).shift(0.23, 0.), at(100)]),
    ];
    NEXT, 230, ["iconoir/skip-next.svg"] => [
        track(r#"<path d="M6.65 5.1Q5 4 5 6.15v11.7q0 2.15 1.65 1.05L14.4 13q1.3-1 0-2Z"/>"#, [12., 12.], Out,
            &[at(0), at(20).shift(-0.84, 0.), at(48).shift(2.15, 0.), at(74).shift(-0.37, 0.), at(100)]),
        track(r#"<path d="M18.65 5v14"/>"#, [12., 12.], Out,
            &[at(0), at(41), at(57).shift(0.98, 0.), at(78).shift(-0.23, 0.), at(100)]),
    ];
    REWIND, 270, ["iconoir/backward-15-seconds.svg"] => [
        track(r#"<path d="M3.3 12.8a8.75 8.75 0 1 0 8.75-8.75H4.3M6.55 1.8 4.3 4.05 6.55 6.3"/>"#, [12., 12.8], Out,
            &[at(0), at(38).turn(-38.), at(78).turn(2.), at(100)]),
        track(r#"<path d="M8.15 10.5 9.4 9.6v6.5M15.66 9.6H12.5v3.1h1.94q1.5 0 1.5 1.6v.33q0 1.47-1.5 1.47h-2" stroke-width="1.5"/>"#, [12., 12.], Out,
            &[at(0), at(18).scale(0.83, 0.83), at(58).scale(1.06, 1.06), at(100)]),
    ];
    FORWARD, 270, ["iconoir/forward-15-seconds.svg"] => [
        track(r#"<path d="M20.7 12.8A8.75 8.75 0 1 1 12 4.05h7.7M17.45 1.8 19.7 4.05 17.45 6.3"/>"#, [12., 12.8], Out,
            &[at(0), at(38).turn(38.), at(78).turn(-2.), at(100)]),
        track(r#"<path d="M8.15 10.5 9.4 9.6v6.5M15.66 9.6H12.5v3.1h1.94q1.5 0 1.5 1.6v.33q0 1.47-1.5 1.47h-2" stroke-width="1.5"/>"#, [12., 12.], Out,
            &[at(0), at(18).scale(0.83, 0.83), at(58).scale(1.06, 1.06), at(100)]),
    ];
    REPLAY, 310, ["custom/restart.svg"] => [
        track(r#"<path d="M3.3 10.4a8.9 8.9 0 1 0 2.35-4.52L3.1 8.1M3.1 3.3v4.8h4.8"/>"#, [12., 12.], Smooth,
            &[at(0), at(100).turn(-360.)]),
        track(r#"<path d="M10 9v6l5-3Z"/>"#, [12., 12.], Out,
            &[at(0), at(28).scale(0.55, 0.55), at(68).scale(1.13, 1.13), at(100)]),
    ];
    PLAYLIST, 310, ["iconoir/playlist-play.svg"] => [
        track(r#"<path d="M3 5.5h17"/>"#, [3., 5.5], Out,
            &[at(0), at(8).scale(0.12, 1.).fade(0.13), at(52), at(100)]),
        track(r#"<path d="M3 11.6h17"/>"#, [3., 11.6], Out,
            &[at(0), at(21).scale(0.12, 1.).fade(0.13), at(70), at(100)]),
        track(r#"<path d="M3 17.7h9"/>"#, [3., 17.7], Out,
            &[at(0), at(32).scale(0.12, 1.).fade(0.13), at(83), at(100)]),
        track(r#"<path d="M17 14.9v6l4.6-3Z"/>"#, [12., 12.], Out,
            &[at(0), at(45), at(70).shift(1.1, 0.), at(100)]),
    ];
    VOLUME, 280, ["iconoir/sound-high.svg"] => [
        fixed(r#"<path d="M2.2 9.9q0-1.4 1.4-1.4h2.6L11.6 4.55q.98-.72.98.53v13.84q0 1.25-.98.53L6.2 15.5H3.6q-1.4 0-1.4-1.4Z"/>"#),
        track(r#"<path d="M16 8.9q2.65 3.1 0 6.2"/>"#, [13., 12.], Out,
            &[at(0), at(14).scale(0.72, 0.72).fade(0.22), at(53).scale(1.09, 1.09), at(100)]),
        track(r#"<path d="M19.15 5.6q5.6 6.4 0 12.8"/>"#, [13., 12.], Out,
            &[at(0), at(33).scale(0.72, 0.72).fade(0.22), at(72).scale(1.09, 1.09), at(100)]),
    ];
    MUTE, 230, ["iconoir/sound-off.svg"] => [
        fixed(r#"<path d="M2.2 9.9q0-1.4 1.4-1.4h2.6L11.6 4.55q.98-.72.98.53v13.84q0 1.25-.98.53L6.2 15.5H3.6q-1.4 0-1.4-1.4Z"/>"#),
        track(r#"<path d="M16.65 9.45 21.75 14.55"/>"#, [16.65, 9.45], Out,
            &[at(0), at(8).scale(0.12, 0.12).fade(0.13), at(59), at(100)]),
        track(r#"<path d="M21.75 9.45 16.65 14.55"/>"#, [21.75, 9.45], Out,
            &[at(0), at(34).scale(0.12, 0.12).fade(0.13), at(99), at(100)]),
    ];
    SPEED, 310, ["custom/speed.svg"] => [
        fixed(r#"<path d="M5.64 19.36a9 9 0 1 1 12.72 0M5.8 13h.7M12 6.8v.7M18.2 13h-.7"/>"#),
        track(r#"<path d="M12 13l4.2-4.2"/>"#, [12., 13.], Out,
            &[at(0), at(18).turn(-48.), at(57).turn(36.), at(82).turn(-7.), at(100)]),
        fixed(r#"<circle cx="12" cy="13" r="1.58" fill="currentColor" stroke="none"/>"#),
    ];
    LOOP, 300, ["iconoir/repeat.svg"] => [
        track(r#"<path d="M3.2 12V10a4 4 0 0 1 4-4h11.95m-3-3 3 3-3 3"/>"#, [12., 12.], Out,
            &[at(0), at(44).shift(1.8, 0.), at(78).shift(-0.45, 0.), at(100)]),
        track(r#"<path d="M20.8 12v2a4 4 0 0 1-4 4H4.85m3 3-3-3 3-3"/>"#, [12., 12.], Out,
            &[at(0), at(44).shift(-1.8, 0.), at(78).shift(0.45, 0.), at(100)]),
    ];
    SHUFFLE, 320, ["iconoir/shuffle.svg"] => [
        track(r#"<path d="M2.7 6.6H5c2.4 0 3.6 1.63 4.5 3.02"/>"#, [2.7, 6.6], Out,
            &[at(0), at(8).fade(0.13), at(40), at(100)]),
        track(r#"<path d="M14.6 14.7c1 1.7 2.25 2.7 4.4 2.7h2"/>"#, [14.6, 14.7], Out,
            &[at(0), at(40).fade(0.13), at(85), at(100)]),
        track(r#"<path d="M18.6 14.8 21.2 17.4 18.6 20"/>"#, [12., 12.], Out,
            &[at(0), at(55), at(78).shift(1.12, 0.), at(100)]),
        track(r#"<path d="M2.7 17.4H5c6.1 0 7.3-10.8 13.7-10.8h2.5"/>"#, [2.7, 17.4], Out,
            &[at(0), at(9).fade(0.13), at(79), at(100)]),
        track(r#"<path d="M18.6 4 21.2 6.6 18.6 9.2"/>"#, [12., 12.], Out,
            &[at(0), at(51), at(72).shift(1.1, 0.), at(100)]),
    ];
    SLEEP, 330, ["iconoir/half-moon.svg", "iconoir/timer.svg"] => [
        track(r#"<path d="M20.88 14.4a9.2 9.2 0 1 1-11.3-11.3A9.03 9.03 0 0 0 20.88 14.4Z"/>"#, [12., 12.], Out,
            &[at(0), at(35).turn(-12.), at(74).turn(4.), at(100)]),
        track(r#"<path d="M16.6 3v5.5M13.85 5.75h5.5"/>"#, [16.6, 5.75], Out,
            &[at(0), at(34).turn(51.).scale(0.68, 0.68), at(69).turn(90.).scale(1.18, 1.18), at(100)]),
        track(r#"<path d="M20.4 7.8999999999999995q.2 1.6 1.8 1.8q-1.6 .2 -1.8 1.8q-.2 -1.6 -1.8 -1.8q1.6 -.2 1.8 -1.8" fill="currentColor" stroke="none"/>"#, [20.4, 9.7], Out,
            &[at(0).fade(0.), at(29).scale(0.1, 0.1).fade(0.), at(54).scale(1.18, 1.18), at(76).scale(0.96, 0.96), at(94).turn(60.).scale(0.2, 0.2).fade(0.), at(100).fade(0.)]),
    ];
    AUDIO, 270, ["iconoir/headset.svg"] => [
        fixed(r#"<path d="M3.2 13.5V12a8.8 8.8 0 0 1 17.6 0v1.5"/>"#),
        track(r#"<rect x="2.1" y="12.2" width="4.8" height="8.2" rx="1.95"/>"#, [12., 12.], Out,
            &[at(0), at(32).shift(1., 1.), at(68).shift(-0.2, -0.3), at(100)]),
        track(r#"<rect x="17.1" y="12.2" width="4.8" height="8.2" rx="1.95"/>"#, [12., 12.], Out,
            &[at(0), at(15), at(49).shift(-1., 1.), at(80).shift(0.2, -0.3), at(100)]),
        track(r#"<path d="M10.3 15v2m3.4-4v5"/>"#, [12., 16.], Out,
            &[at(0).fade(0.), at(30).scale(1., 0.2).fade(0.), at(54), at(83).scale(1., 0.2).fade(0.), at(100).fade(0.)]),
    ];
    AIRPLAY, 300, ["iconoir/airplay.svg"] => [
        fixed(r#"<path d="M5.7 17.3H4.3q-1.8 0-1.8-1.8V5.8Q2.5 4 4.3 4h15.4q1.8 0 1.8 1.8v9.7q0 1.8-1.8 1.8h-1.4"/>"#),
        track(r#"<path d="M7.3 20.3 12 14l4.7 6.3Z"/>"#, [12., 12.], Out,
            &[at(0), at(30).shift(0., 1.), at(57).shift(0., -1.6), at(84).shift(0., 0.35), at(100)]),
        track(r#"<path d="M8.1 11.1q3.9-3.6 7.8 0"/>"#, [12., 12.], Out,
            &[at(0).fade(0.), at(26).shift(0., 1.).scale(0.7, 0.7).fade(0.), at(59), at(92).shift(0., -2.1).scale(1.2, 1.2).fade(0.), at(100).fade(0.)]),
    ];
    DANMAKU, 320, ["custom/danmaku-on.svg"] => [
        fixed(r#"<rect x="2.5" y="4.5" width="19" height="15" rx="2.8"/>"#),
        track(r#"<path d="M6 9.5h7m3 0h2"/>"#, [12., 12.], Smooth,
            &[at(0), at(9), at(32).shift(-2.9, 0.).fade(0.), at(33).shift(3.1, 0.).fade(0.), at(78), at(100)]),
        track(r#"<path d="M6 14.5h2m3 0h7"/>"#, [12., 12.], Smooth,
            &[at(0), at(26), at(49).shift(-2.9, 0.).fade(0.), at(50).shift(3.1, 0.).fade(0.), at(95), at(100)]),
    ];
    DANMAKU_OFF, 260, ["custom/danmaku-off.svg"] => [
        fixed(r#"<path d="M8 4.5h11a2.5 2.5 0 0 1 2.5 2.5v10q0 .85-.4 1.35M16 19.5H5A2.5 2.5 0 0 1 2.5 17V7q0-.85.4-1.35"/>"#),
        track(r#"<path d="M13 9.5h5M6 14.5h4.5"/>"#, [12., 12.], Out,
            &[at(0), at(43).scale(0.72, 1.), at(100)]),
        track(r#"<path d="M3 3 21 21"/>"#, [3., 3.], Out,
            &[at(0), at(8).scale(0.12, 0.12).fade(0.13), at(92), at(100)]),
    ];
    DANMAKU_SETTINGS, 300, ["custom/danmaku-settings.svg"] => [
        fixed(r#"<path d="M10.5 19.5H5A2.5 2.5 0 0 1 2.5 17V7A2.5 2.5 0 0 1 5 4.5h14A2.5 2.5 0 0 1 21.5 7v3.5"/>"#),
        track(r#"<path d="M6 9.5h7.5"/>"#, [6., 9.5], Out,
            &[at(0), at(32).scale(0.57, 1.), at(100)]),
        track(r#"<path d="M6 14h3.5"/>"#, [6., 14.], Out,
            &[at(0), at(52).scale(0.46, 1.), at(100)]),
        fixed(r#"<circle cx="17.5" cy="17.2" r="2.42"/>"#),
        track(r#"<path d="M17.5 13.2v1.45m0 5.1v1.45M14 15.2l1.3.73m4.4 2.54 1.3.73M21 15.2l-1.3.73m-4.4 2.54-1.3.73"/>"#, [17.5, 17.2], Smooth,
            &[at(0), at(100).turn(60.)]),
    ];
    SUBTITLES, 280, ["iconoir/closed-captions-tag.svg"] => [
        fixed(r#"<rect x="2.5" y="4.5" width="19" height="15" rx="2.8"/>"#),
        track(r#"<path d="M10.3 10a2.63 2.63 0 1 0 0 4"/>"#, [10.3, 10.], Out,
            &[at(0), at(8).fade(0.13), at(76), at(100)]),
        track(r#"<path d="M17.7 10a2.63 2.63 0 1 0 0 4"/>"#, [17.7, 10.], Out,
            &[at(0), at(27).fade(0.13), at(99), at(100)]),
    ];
    PIP, 310, ["custom/picture-in-picture.svg"] => [
        fixed(r#"<rect x="2" y="4" width="20" height="16" rx="2.5"/>"#),
        track(r#"<rect x="11" y="11" width="7.7" height="6" rx="1.1"/>"#, [15., 14.], Out,
            &[at(0), at(32).shift(-1.9, -1.65).scale(1.45, 1.45), at(74).scale(0.89, 0.89), at(100)]),
        track(r#"<path d="M5 7l3 3m-3 0h3V7"/>"#, [12., 12.], Out,
            &[at(0), at(25).shift(-0.55, -0.5), at(60).shift(0.9, 0.9), at(100)]),
    ];
    ASPECT, 250, ["custom/aspect.svg"] => [
        fixed(r#"<rect x="2" y="4" width="20" height="16" rx="2.5"/>"#),
        track(r#"<path d="M10.5 8.8H7V12m0-3.2L10.7 12.5"/>"#, [12., 12.], Out,
            &[at(0), at(50).shift(-1.5, -1.1), at(100)]),
        track(r#"<path d="M13.5 15.2H17V12m0 3.2L13.3 11.5"/>"#, [12., 12.], Out,
            &[at(0), at(50).shift(1.5, 1.1), at(100)]),
    ];
    FULLSCREEN, 260, ["iconoir/expand.svg"] => [
        track(r#"<path d="M8.55 4h-4.55v4.55"/>"#, [12., 12.], Out,
            &[at(0), at(24).shift(1.5, 1.5), at(62).shift(-1.45, -1.45), at(100)]),
        track(r#"<path d="M15.45 4h4.55v4.55"/>"#, [12., 12.], Out,
            &[at(0), at(24).shift(-1.5, 1.5), at(62).shift(1.45, -1.45), at(100)]),
        track(r#"<path d="M8.55 20h-4.55v-4.55"/>"#, [12., 12.], Out,
            &[at(0), at(24).shift(1.5, -1.5), at(62).shift(-1.45, 1.45), at(100)]),
        track(r#"<path d="M15.45 20h4.55v-4.55"/>"#, [12., 12.], Out,
            &[at(0), at(24).shift(-1.5, -1.5), at(62).shift(1.45, 1.45), at(100)]),
    ];
    SCREENSHOT, 300, ["iconoir/camera.svg"] => [
        fixed(r#"<path d="M4.3 6.8h2L8.3 4h7.4l2 2.8h2q2 0 2 2v9.5q0 2-2 2H4.3q-2 0-2-2V8.8q0-2 2-2Z"/>"#),
        track(r#"<circle cx="12" cy="13.15" r="4.06"/>"#, [12., 13.15], Out,
            &[at(0), at(32).scale(0.43, 0.43), at(62).scale(1.1, 1.1), at(100)]),
        track(r#"<path d="M19.7 1.65q.2 2.15 2.35 2.35q-2.15 .2 -2.35 2.35q-.2 -2.15 -2.35 -2.35q2.15 -.2 2.35 -2.35" fill="currentColor" stroke="none"/>"#, [19.7, 4.], Out,
            &[at(0).fade(0.), at(13).scale(0.1, 0.1).fade(0.), at(38).scale(1.18, 1.18), at(60).scale(0.96, 0.96), at(78).turn(60.).scale(0.2, 0.2).fade(0.), at(100).fade(0.)]),
    ];
    LIKE, 300, ["iconoir/thumbs-up.svg"] => [
        track(r#"<path d="M16.47 20H4.1a.6.6 0 0 1-.6-.6V9.6a.6.6 0 0 1 .6-.6h2.77a2 2 0 0 0 1.71-.97l2.71-4.52c.59-.97 1.96-1.07 2.68-.18a1.69 1.69 0 0 1 .28 1.49l-1.02 3.41a.6.6 0 0 0 .58.77h4.57a2 2 0 0 1 1.93 2.53l-1.91 7a2 2 0 0 1-1.93 1.47Z"/><path d="M7 20V9"/>"#, [8., 14.], Out,
            &[at(0), at(19).shift(0., 1.).turn(6.).scale(0.88, 0.88), at(46).shift(0., -0.6).turn(-9.).scale(1.03, 1.03), at(75).turn(3.), at(100)]),
        track(r#"<path d="M17 6l2-2M19.35 8.1l2.5-.6"/>"#, [12., 12.], Out,
            &[at(0).fade(0.), at(18).shift(-1., 1.).fade(0.), at(44), at(75).shift(1.8, -1.8).fade(0.), at(100).fade(0.)]),
    ];
    COIN, 340, ["custom/coin-single.svg"] => [
        track(r#"<circle cx="12" cy="12" r="9"/><path d="M8.5 8.5h7M12 8.5v8M9.5 11.5v4M14.5 11.5v4"/>"#, [12., 12.], Linear,
            &[at(0), at(19).shift(0., -1.25).scale(0.13, 0.99), at(39).shift(0., -1.45).scale(-1., 1.), at(59).shift(0., -0.67).scale(-0.13, 0.99), at(82).shift(0., 0.6).scale(1.055, 0.93), at(100)]),
    ];
    TRIPLE, 360, [] => [
        track(r#"<path d="M3.8 14.3h16.4M5.5 18.6h13"/>"#, [12., 12.], Out,
            &[at(0), at(22).scale(0.9, 1.), at(64).scale(1.06, 1.), at(100)]),
        track(r#"<path d="M2.3 10.7V7.6h1.25l1.35-2.4v2h2.3l-.8 3.5Z" stroke-width="1.45"/>"#, [5., 8.], Out,
            &[at(0), at(1), at(25).shift(0., -1.7).scale(1.09, 1.09), at(51).scale(0.97, 0.97), at(100)]),
        track(r#"<circle cx="12" cy="8.2" r="2.48" stroke-width="1.55"/><circle cx="12" cy="8.2" r="0.69" fill="currentColor" stroke="none"/>"#, [12., 8.], Out,
            &[at(0), at(18), at(42).shift(0., -1.7).scale(1.09, 1.09), at(68).scale(0.97, 0.97), at(100)]),
        track(r#"<path d="M19 4.5 20.1 6.56l2.34.37-1.72 1.7.38 2.32L19 9.88l-2.1 1.07.38-2.32-1.72-1.7 2.34-.37Z" fill="currentColor" stroke="none"/>"#, [19., 8.], Out,
            &[at(0), at(35), at(59).shift(0., -1.7).scale(1.09, 1.09), at(85).scale(0.97, 0.97), at(100)]),
    ];
    FOLLOW, 280, [] => [
        track(r#"<circle cx="9" cy="7.75" r="4.25"/>"#, [12., 12.], Out,
            &[at(0), at(32).shift(0., -1.), at(60).shift(0., 0.3), at(100)]),
        fixed(r#"<path d="M2 20q0-5.5 7-5.5t7 5.5"/>"#),
        track(r#"<path d="M18.7 7.6v6.8M15.3 11h6.8"/>"#, [18.7, 11.], Smooth,
            &[at(0), at(36).turn(31.).scale(0.68, 0.68), at(74).turn(94.).scale(1.12, 1.12), at(100).turn(90.)]),
    ];
    COMMENTS, 350, ["iconoir/chat-bubble.svg", "iconoir/chat-bubble-empty.svg"] => [
        track(r#"<path d="M21.5 11.55a9.5 9.2 0 0 1-9.5 9.2 10 10 0 0 1-4.5-1.08L3 21l.95-4.6A9.5 9.2 0 1 1 21.5 11.55Z"/>"#, [3., 21.], Out,
            &[at(0), at(25).scale(1.03, 1.03), at(60), at(100)]),
        track(r#"<circle cx="7.7" cy="11.6" r="1.23" fill="currentColor" stroke="none"/>"#, [12., 12.], Out,
            &[at(0), at(1), at(24).shift(0., -2.), at(52).shift(0., 0.4), at(67), at(100)]),
        track(r#"<circle cx="12" cy="11.6" r="1.23" fill="currentColor" stroke="none"/>"#, [12., 12.], Out,
            &[at(0), at(16), at(39).shift(0., -2.), at(67).shift(0., 0.4), at(82), at(100)]),
        track(r#"<circle cx="16.3" cy="11.6" r="1.23" fill="currentColor" stroke="none"/>"#, [12., 12.], Out,
            &[at(0), at(31), at(54).shift(0., -2.), at(82).shift(0., 0.4), at(97), at(100)]),
    ];
    REPOST, 280, ["custom/repost.svg"] => [
        track(r#"<path d="M2 9l3-3 3 3M13 18H7a2 2 0 0 1-2-2V6"/>"#, [12., 12.], Out,
            &[at(0), at(40).shift(0., -2.3), at(73).shift(0., 0.36), at(100)]),
        track(r#"<path d="M22 15l-3 3-3-3M11 6h6q2 0 2 2v10"/>"#, [12., 12.], Out,
            &[at(0), at(15), at(56).shift(0., 2.3), at(83).shift(0., -0.36), at(100)]),
    ];
    SHARE, 270, ["iconoir/share-ios.svg"] => [
        track(r#"<path d="M20 13v6q0 2-2 2H6q-2 0-2-2v-6"/>"#, [12., 21.], Out,
            &[at(0), at(45).scale(1.11, 1.), at(100)]),
        track(r#"<path d="M12 15V3m-3.5 3.5L12 3l3.5 3.5"/>"#, [12., 12.], Out,
            &[at(0), at(22).shift(0., 1.9), at(56).shift(0., -1.7), at(81).shift(0., 0.3), at(100)]),
    ];
    SEND, 320, ["iconoir/send-diagonal.svg"] => [
        track(r#"<path d="M21.4 3 11.1 21l-1.45-8.44L2 8.4Z"/><path d="M9.65 12.56 21.4 3"/>"#, [12., 12.], Smooth,
            &[at(0), at(19).shift(-1.1, 0.75), at(43).shift(4., -3.).scale(0.82, 0.82).fade(0.), at(44).shift(-4., 3.).scale(0.82, 0.82).fade(0.), at(88).shift(0.3, -0.2), at(100)]),
    ];
    REFRESH, 330, ["iconoir/refresh.svg"] => [
        track(r#"<path d="M21.3 13.6A9.4 9.4 0 1 1 20.4 8"/><path d="M15.95 8h4.95V3.05"/>"#, [12., 12.], Smooth,
            &[at(0), at(100).turn(360.)]),
    ];
    BACK_TOP, 240, [] => [
        track(r#"<path d="M12 20.7V7.5M6.4 13.1 12 7.5l5.6 5.6"/>"#, [12., 12.], Out,
            &[at(0), at(18).shift(0., 1.3), at(54).shift(0., -2.15), at(83).shift(0., 0.25), at(100)]),
        track(r#"<path d="M5.7 3.5h12.6"/>"#, [12., 12.], Out,
            &[at(0), at(41), at(60).shift(0., -0.94), at(100)]),
    ];
    LINK, 280, ["iconoir/link.svg"] => [
        track(r#"<path d="M13 6.2l2-2A3.8 3.8 0 0 1 20.4 9.6L17 13a3.8 3.8 0 0 1-5.4 0"/>"#, [12., 12.], Out,
            &[at(0), at(26).shift(1., -1.), at(61).shift(-0.65, 0.65), at(100)]),
        track(r#"<path d="M11 17.8l-2 2a3.8 3.8 0 0 1-5.4-5.4L7 11a3.8 3.8 0 0 1 5.4 0"/>"#, [12., 12.], Out,
            &[at(0), at(26).shift(-1., 1.), at(61).shift(0.65, -0.65), at(100)]),
    ];
    SCAN, 340, ["iconoir/scan-qr-code.svg"] => [
        track(r#"<path d="M3 7V3h4M17 3h4v4M3 17v4h4M17 21h4v-4"/>"#, [12., 12.], Out,
            &[at(0), at(64), at(81).scale(0.9, 0.9), at(100)]),
        track(r#"<path d="M5.7 12h12.6"/>"#, [12., 12.], Linear,
            &[at(0), at(22).shift(0., -5.), at(74).shift(0., 5.), at(100)]),
    ];
    ROTATE, 320, ["custom/rotate-screen.svg"] => [
        fixed(r#"<path d="M13 2.2a10 10 0 0 1 8.5 7M18 8l3.7 1.6L22 5.8M11 21.8a10 10 0 0 1-8.5-7M6 16l-3.7-1.6L2 18.2"/>"#),
        track(r#"<rect x="7.9" y="5.2" width="8.2" height="13.6" rx="1.8" transform="rotate(-38 12 12)"/>"#, [12., 12.], Smooth,
            &[at(0), at(44).turn(-52.), at(59).turn(-52.), at(100)]),
    ];
    LOCK, 260, ["custom/lock.svg"] => [
        track(r#"<path d="M8 11V7a4 4 0 0 1 8 0v4"/>"#, [12., 11.], Out,
            &[at(0), at(22).scale(1., 1.12), at(56).scale(1., 0.7), at(79).scale(1., 1.03), at(100)]),
        fixed(r#"<rect x="5" y="11" width="14" height="10" rx="2.5"/>"#),
        track(r#"<path d="M12 14.7v2.6" stroke-width="2.15"/>"#, [12., 16.], Out,
            &[at(0), at(45), at(63).scale(1., 0.32), at(100)]),
    ];
    SIDEBAR, 280, ["iconoir/layout-left.svg"] => [
        fixed(r#"<rect x="2.5" y="4" width="19" height="16" rx="2.45"/>"#),
        track(r#"<path d="M10 4.5v15"/>"#, [12., 12.], Out,
            &[at(0), at(46).shift(-3.5, 0.), at(80).shift(0.3, 0.), at(100)]),
        track(r#"<circle cx="6.25" cy="9" r="1" fill="currentColor" stroke="none"/><circle cx="6.25" cy="13.4" r="1" fill="currentColor" stroke="none"/>"#, [6.25, 11.], Out,
            &[at(0), at(46).shift(-1.8, 0.).scale(0.5, 0.5), at(80).shift(0.15, 0.), at(100)]),
    ];
    MORE, 300, ["iconoir/more-horiz.svg", "custom/more.svg"] => [
        track(r#"<circle cx="5" cy="12" r="1.64" fill="currentColor" stroke="none"/>"#, [12., 12.], Out,
            &[at(0), at(30).shift(3., 0.), at(69).shift(-0.65, 0.), at(100)]),
        track(r#"<circle cx="12" cy="12" r="1.64" fill="currentColor" stroke="none"/>"#, [12., 12.], Out,
            &[at(0), at(40).scale(1.5, 1.5), at(75).scale(0.81, 0.81), at(100)]),
        track(r#"<circle cx="19" cy="12" r="1.64" fill="currentColor" stroke="none"/>"#, [12., 12.], Out,
            &[at(0), at(10), at(50).shift(-3., 0.), at(82).shift(0.65, 0.), at(100)]),
    ];
}
