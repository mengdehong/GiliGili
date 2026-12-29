use media_core::playlist::{EndBehavior, Order, Playlist};

#[test]
fn rejects_an_invalid_start_or_selection() {
    assert!(Playlist::<&str>::new(vec![], 0, Order::Forward).is_none());
    assert!(Playlist::new(vec!["one"], 1, Order::Reverse).is_none());

    let mut playlist = Playlist::new(vec!["one", "two", "three"], 1, Order::Reverse).unwrap();
    assert_eq!(playlist.entries(), &["one", "two", "three"]);
    assert_eq!(playlist.current_index(), 1);
    assert_eq!(playlist.select(3), None);
    assert_eq!(playlist.current(), &"two");
    assert_eq!(playlist.select(0), Some(&"one"));
    assert_eq!(playlist.current_index(), 0);
}

#[test]
fn moves_in_play_order_and_holds_at_both_bounds() {
    for (order, first, last) in [(Order::Forward, 0, 2), (Order::Reverse, 2, 0)] {
        let mut playlist = Playlist::new(vec![0, 1, 2], first, order).unwrap();

        assert_eq!(playlist.previous_item(), None);
        assert_eq!(playlist.current_index(), first);
        assert_eq!(playlist.next_item(), Some(&1));
        assert_eq!(playlist.next_item(), Some(&last));
        assert_eq!(playlist.next_item(), None);
        assert_eq!(playlist.current_index(), last);
        assert_eq!(playlist.previous_item(), Some(&1));
        assert_eq!(playlist.previous_item(), Some(&first));
    }
}

#[test]
fn applies_finish_behavior_in_both_orders() {
    for (order, first, last) in [(Order::Forward, 0, 2), (Order::Reverse, 2, 0)] {
        let mut playlist = Playlist::new(vec![0, 1, 2], 1, order).unwrap();

        assert_eq!(playlist.finished_index(EndBehavior::Stop), None);
        assert_eq!(playlist.finished_index(EndBehavior::RepeatCurrent), Some(1));
        assert_eq!(playlist.finished_index(EndBehavior::Advance), Some(last));
        assert_eq!(playlist.current_index(), 1);
        assert_eq!(playlist.on_finished(EndBehavior::Stop), None);
        assert_eq!(playlist.current_index(), 1);
        assert_eq!(playlist.on_finished(EndBehavior::RepeatCurrent), Some(&1));
        assert_eq!(playlist.current_index(), 1);
        assert_eq!(playlist.on_finished(EndBehavior::Advance), Some(&last));
        assert_eq!(playlist.on_finished(EndBehavior::Advance), None);
        assert_eq!(playlist.current_index(), last);
        assert_eq!(playlist.finished_index(EndBehavior::RepeatList), Some(first));
        assert_eq!(playlist.current_index(), last);
        assert_eq!(playlist.on_finished(EndBehavior::RepeatList), Some(&first));
        assert_eq!(playlist.on_finished(EndBehavior::RepeatList), Some(&1));
    }
}

#[test]
fn repeats_a_single_entry_without_moving_past_it() {
    for order in [Order::Forward, Order::Reverse, Order::Shuffle] {
        let mut playlist = Playlist::single("only", order);

        assert_eq!(playlist.order(), order);
        assert_eq!(playlist.next_item(), None);
        assert_eq!(playlist.previous_item(), None);
        assert_eq!(playlist.on_finished(EndBehavior::Stop), None);
        assert_eq!(playlist.on_finished(EndBehavior::Advance), None);
        assert_eq!(playlist.on_finished(EndBehavior::RepeatCurrent), Some(&"only"));
        assert_eq!(playlist.on_finished(EndBehavior::RepeatList), Some(&"only"));
        assert_eq!(playlist.current_index(), 0);
    }
}

#[test]
fn changing_order_keeps_the_selection_and_related_follows_the_list_before_stopping() {
    let mut playlist = Playlist::new(vec![0, 1, 2, 3], 2, Order::Forward).unwrap();

    playlist.set_order(Order::Reverse);

    assert_eq!(playlist.current(), &2);
    assert_eq!(playlist.previous_index(), Some(3));
    assert_eq!(playlist.next_index(), Some(1));
    assert_eq!(playlist.on_finished(EndBehavior::Related), Some(&1));
    assert_eq!(playlist.on_finished(EndBehavior::Related), Some(&0));
    assert_eq!(playlist.on_finished(EndBehavior::Related), None);
    assert_eq!(playlist.current(), &0);
}

mod property_tests {
    use media_core::playlist::{EndBehavior, Order, Playlist};
    use proptest::prelude::*;

    #[derive(Clone, Debug)]
    enum PlaylistOp {
        Next,
        Prev,
        Select(usize),
        SetOrder(Order),
        Append(u32),
        Extend(Vec<u32>),
        OnFinished(EndBehavior),
    }

    fn order_strategy() -> impl Strategy<Value = Order> {
        prop_oneof![Just(Order::Forward), Just(Order::Reverse), Just(Order::Shuffle),]
    }

    fn end_behavior_strategy() -> impl Strategy<Value = EndBehavior> {
        prop_oneof![
            Just(EndBehavior::Stop),
            Just(EndBehavior::Advance),
            Just(EndBehavior::RepeatCurrent),
            Just(EndBehavior::RepeatList),
            Just(EndBehavior::Related),
        ]
    }

    fn op_strategy() -> impl Strategy<Value = PlaylistOp> {
        prop_oneof![
            Just(PlaylistOp::Next),
            Just(PlaylistOp::Prev),
            (0usize..24).prop_map(PlaylistOp::Select),
            order_strategy().prop_map(PlaylistOp::SetOrder),
            any::<u32>().prop_map(PlaylistOp::Append),
            prop::collection::vec(any::<u32>(), 0..=4).prop_map(PlaylistOp::Extend),
            end_behavior_strategy().prop_map(PlaylistOp::OnFinished),
        ]
    }

    fn check_shuffle_permutation(playlist: &Playlist<u32>) -> Result<(), TestCaseError> {
        if playlist.order() != Order::Shuffle {
            return Ok(());
        }
        let len = playlist.entries().len();
        let current = playlist.current_index();
        let mut walk = playlist.clone();
        while walk.previous_item().is_some() {}
        let head = walk.current_index();
        let mut visited = vec![head];
        while walk.next_item().is_some() {
            visited.push(walk.current_index());
            prop_assert!(visited.len() <= len);
        }
        prop_assert_eq!(visited.len(), len);
        prop_assert!(visited.contains(&current));
        let mut sorted = visited.clone();
        sorted.sort_unstable();
        prop_assert_eq!(sorted, (0..len).collect::<Vec<_>>());
        prop_assert_eq!(walk.finished_index(EndBehavior::RepeatList), Some(head));
        let wrapped = walk.on_finished(EndBehavior::RepeatList).copied();
        prop_assert_eq!(wrapped, Some(playlist.entries()[head]));
        prop_assert_eq!(walk.current_index(), head);
        Ok(())
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 128,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn playlist_stateful_model_preserves_invariants(
            initial in prop::collection::vec(any::<u32>(), 1..=12),
            start_seed in any::<usize>(),
            initial_order in order_strategy(),
            ops in prop::collection::vec(op_strategy(), 1..=50),
        ) {
            let start = start_seed % initial.len();
            prop_assert!(Playlist::new(initial.clone(), initial.len(), initial_order).is_none());
            let mut playlist = Playlist::new(initial.clone(), start, initial_order).unwrap();
            let mut model_entries = initial;
            let mut model_index = start;
            let mut model_order = initial_order;

            check_shuffle_permutation(&playlist)?;

            for op in ops {
                let before_index = playlist.current_index();
                let before_value = *playlist.current();
                match op {
                    PlaylistOp::Next => {
                        let expected_next = playlist.next_index();
                        let actual = playlist.next_item().copied();
                        match model_order {
                            Order::Forward => {
                                let expected = (model_index + 1 < model_entries.len())
                                    .then(|| {
                                        model_index += 1;
                                        model_entries[model_index]
                                    });
                                prop_assert_eq!(actual, expected);
                                prop_assert_eq!(playlist.current_index(), model_index);
                            }
                            Order::Reverse => {
                                let expected = model_index.checked_sub(1).map(|idx| {
                                    model_index = idx;
                                    model_entries[model_index]
                                });
                                prop_assert_eq!(actual, expected);
                                prop_assert_eq!(playlist.current_index(), model_index);
                            }
                            Order::Shuffle => {
                                prop_assert_eq!(actual.is_some(), expected_next.is_some());
                                if let Some(idx) = expected_next {
                                    prop_assert_eq!(playlist.current_index(), idx);
                                    prop_assert_eq!(actual, Some(model_entries[idx]));
                                    model_index = idx;
                                } else {
                                    prop_assert_eq!(playlist.current_index(), before_index);
                                }
                            }
                        }
                        if actual.is_some() {
                            prop_assert_eq!(playlist.previous_index(), Some(before_index));
                            let mut back = playlist.clone();
                            prop_assert_eq!(back.previous_item().copied(), Some(before_value));
                            prop_assert_eq!(back.current_index(), before_index);
                        }
                    }
                    PlaylistOp::Prev => {
                        let expected_prev = playlist.previous_index();
                        let actual = playlist.previous_item().copied();
                        match model_order {
                            Order::Forward => {
                                let expected = model_index.checked_sub(1).map(|idx| {
                                    model_index = idx;
                                    model_entries[model_index]
                                });
                                prop_assert_eq!(actual, expected);
                                prop_assert_eq!(playlist.current_index(), model_index);
                            }
                            Order::Reverse => {
                                let expected = (model_index + 1 < model_entries.len())
                                    .then(|| {
                                        model_index += 1;
                                        model_entries[model_index]
                                    });
                                prop_assert_eq!(actual, expected);
                                prop_assert_eq!(playlist.current_index(), model_index);
                            }
                            Order::Shuffle => {
                                prop_assert_eq!(actual.is_some(), expected_prev.is_some());
                                if let Some(idx) = expected_prev {
                                    prop_assert_eq!(playlist.current_index(), idx);
                                    prop_assert_eq!(actual, Some(model_entries[idx]));
                                    model_index = idx;
                                } else {
                                    prop_assert_eq!(playlist.current_index(), before_index);
                                }
                            }
                        }
                        if actual.is_some() {
                            prop_assert_eq!(playlist.next_index(), Some(before_index));
                            let mut forward = playlist.clone();
                            prop_assert_eq!(forward.next_item().copied(), Some(before_value));
                            prop_assert_eq!(forward.current_index(), before_index);
                        }
                    }
                    PlaylistOp::Select(index) => {
                        let actual = playlist.select(index).copied();
                        if index < model_entries.len() {
                            model_index = index;
                            prop_assert_eq!(actual, Some(model_entries[index]));
                        } else {
                            prop_assert_eq!(actual, None);
                        }
                        prop_assert_eq!(playlist.current_index(), model_index);
                    }
                    PlaylistOp::SetOrder(order) => {
                        playlist.set_order(order);
                        model_order = order;
                        prop_assert_eq!(playlist.current_index(), before_index);
                        prop_assert_eq!(*playlist.current(), before_value);
                        if order == Order::Shuffle {
                            check_shuffle_permutation(&playlist)?;
                        }
                    }
                    PlaylistOp::Append(value) => {
                        playlist.append(value);
                        match model_order {
                            Order::Forward | Order::Shuffle => {
                                model_entries.push(value);
                                prop_assert_eq!(playlist.current_index(), before_index);
                            }
                            Order::Reverse => {
                                model_entries.insert(0, value);
                                model_index += 1;
                                prop_assert_eq!(playlist.current_index(), model_index);
                            }
                        }
                        prop_assert_eq!(*playlist.current(), before_value);
                    }
                    PlaylistOp::Extend(values) => {
                        playlist.extend(values.clone());
                        model_entries.extend(values);
                        prop_assert_eq!(playlist.current_index(), before_index);
                        prop_assert_eq!(*playlist.current(), before_value);
                    }
                    PlaylistOp::OnFinished(behavior) => {
                        let expected_idx = playlist.finished_index(behavior);
                        match (model_order, behavior) {
                            (_, EndBehavior::Stop) => prop_assert_eq!(expected_idx, None),
                            (_, EndBehavior::RepeatCurrent) => {
                                prop_assert_eq!(expected_idx, Some(model_index));
                            }
                            (Order::Forward, EndBehavior::Advance | EndBehavior::Related) => {
                                let next = (model_index + 1 < model_entries.len())
                                    .then_some(model_index + 1);
                                prop_assert_eq!(expected_idx, next);
                            }
                            (Order::Reverse, EndBehavior::Advance | EndBehavior::Related) => {
                                prop_assert_eq!(expected_idx, model_index.checked_sub(1));
                            }
                            (Order::Forward, EndBehavior::RepeatList) => {
                                let next = if model_index + 1 < model_entries.len() {
                                    model_index + 1
                                } else {
                                    0
                                };
                                prop_assert_eq!(expected_idx, Some(next));
                            }
                            (Order::Reverse, EndBehavior::RepeatList) => {
                                let next = model_index
                                    .checked_sub(1)
                                    .unwrap_or(model_entries.len() - 1);
                                prop_assert_eq!(expected_idx, Some(next));
                            }
                            (Order::Shuffle, EndBehavior::Advance | EndBehavior::Related) => {
                                prop_assert_eq!(expected_idx, playlist.next_index());
                            }
                            (Order::Shuffle, EndBehavior::RepeatList) => {
                                prop_assert!(expected_idx.is_some());
                            }
                        }
                        let actual = playlist.on_finished(behavior).copied();
                        if let Some(idx) = expected_idx {
                            model_index = idx;
                            prop_assert_eq!(actual, Some(model_entries[idx]));
                        } else {
                            prop_assert_eq!(actual, None);
                        }
                        prop_assert_eq!(playlist.current_index(), model_index);
                    }
                }

                prop_assert_eq!(playlist.entries(), model_entries.as_slice());
                prop_assert_eq!(playlist.order(), model_order);
                prop_assert!(playlist.current_index() < playlist.entries().len());
                prop_assert_eq!(playlist.current(), &playlist.entries()[playlist.current_index()]);
                prop_assert_eq!(playlist.current_index(), model_index);
            }

            check_shuffle_permutation(&playlist)?;
        }
    }
}
