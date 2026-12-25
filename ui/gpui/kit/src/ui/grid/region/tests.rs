use gpui_kit::{TestAppContext, TestDispatcher};

use super::*;
use crate::gallery::probe::Grid;

fn card(index: usize, height: Pixels, cx: &App) -> AnyElement {
    Grid::track_region(div(), &index, None, false, false, cx)
        .id(("probe-card", index))
        .w_full()
        .child(div().w_full().h(height))
        .into_any_element()
}

#[test]
fn hosted_grid_matches_gpui_at_fractional_column_widths_without_mounting_offscreen_pages() {
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    app.update(gpui_kit::init);
    let cx = app.add_empty_window();
    for width in [px(790.), px(790.5), px(790.)] {
        let mut reference_items = None;
        for reference in [true, false] {
            cx.update(|_, cx| Grid::<usize>::begin_regions(reference, cx));
            cx.draw(point(px(6.), px(4.)), size(width, px(280.)), |_, _| {
                let grid = CardGrid::fit(width.into(), 9., 3);
                div().w(width).h(px(280.)).overflow_hidden().child(grid.uniform_rows(
                    600,
                    px(106.),
                    px(9.),
                    |rows, _, cx| {
                        rows.render_region(Region::new("feed", cx), |index, height| {
                            card(index, height, cx)
                        })
                    },
                ))
            });
            cx.update(|_, cx| {
                let (items, wrong) = Grid::<usize>::take(cx).unwrap();
                assert!(!wrong);
                assert_eq!(Grid::<usize>::region_count(cx), usize::from(!reference));
                assert_eq!(items.len(), 9);
                let layout = items.into_iter().map(|i| (i.target, i.bounds)).collect::<Vec<_>>();
                if reference {
                    reference_items = Some(layout);
                } else {
                    assert_eq!(reference_items.as_ref(), Some(&layout));
                }
            });
        }
    }
}

#[test]
fn hosted_grid_rejects_native_cards_and_legacy_markers_outside_the_backend() {
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    app.update(gpui_kit::init);
    let cx = app.add_empty_window();
    for legacy in [true, false] {
        cx.update(|_, cx| Grid::<usize>::begin_regions(false, cx));
        cx.draw(point(px(0.), px(0.)), size(px(300.), px(160.)), |_, cx| {
            if legacy {
                Grid::track(div(), &0usize, None, false, false, true, cx)
                    .child(div().size_full())
                    .into_any_element()
            } else {
                card(0, px(160.), cx)
            }
        });
        cx.update(|_, cx| {
            assert!(Grid::<usize>::take(cx).unwrap().1);
            assert_eq!(Grid::<usize>::region_count(cx), 0);
        });
    }
}

#[test]
fn hosted_grid_uses_mixed_card_intrinsic_heights_in_the_first_frame_and_after_resize() {
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    app.update(gpui_kit::init);
    let cx = app.add_empty_window();
    for width in [px(636.), px(711.5), px(636.)] {
        let mut expected = None;
        for reference in [true, false] {
            cx.update(|_, cx| Grid::<usize>::begin_regions(reference, cx));
            let bottom = Rc::new(Cell::new(None));
            let end = bottom.clone();
            cx.draw(point(px(8.), px(6.)), size(width, px(500.)), |_, cx| {
                let grid = CardGrid::fit(width.into(), 7., 3);
                let cards = [122., 139., 95., 111., 76.]
                    .into_iter()
                    .enumerate()
                    .map(|(i, h)| card(i, px(h), cx));
                div()
                    .flex()
                    .flex_col()
                    .w(width)
                    .child(grid.region(Region::new("mix", cx), px(13.), cards))
                    .child(div().h(px(5.)))
                    .on_children_prepainted(move |bounds, _, _| end.set(Some(bounds[1].top())))
            });
            let sample = cx.update(|_, cx| {
                let (items, wrong) = Grid::<usize>::take(cx).unwrap();
                assert!(!wrong);
                assert_eq!(Grid::<usize>::region_count(cx), usize::from(!reference));
                (
                    bottom.get(),
                    items.into_iter().map(|i| (i.target, i.bounds)).collect::<Vec<_>>(),
                )
            });
            if reference {
                assert_eq!(sample.0, Some(px(269.)));
                expected = Some(sample);
            } else {
                assert_eq!(expected.as_ref(), Some(&sample));
            }
        }
    }
}

#[test]
fn hosted_grid_keeps_card_bleed_inside_the_outer_viewport() {
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    app.update(gpui_kit::init);
    let cx = app.add_empty_window();
    for reference in [true, false] {
        let masks = Rc::new(RefCell::new(Vec::new()));
        let prepaint = masks.clone();
        let paint = masks.clone();
        cx.update(|_, cx| Grid::<usize>::begin_regions(reference, cx));
        cx.draw(point(px(8.), px(8.)), size(px(248.), px(132.)), |_, _| {
            let grid = CardGrid::fit(232., 8., 1);
            div().size_full().p(px(8.)).overflow_hidden().child(grid.uniform_rows(
                1,
                px(100.),
                px(8.),
                move |rows, _, cx| {
                    rows.render_region(Region::new("background", cx), |_, _| {
                        let prepaint = prepaint.clone();
                        let paint = paint.clone();
                        div()
                            .relative()
                            .size_full()
                            .child(
                                gpui::canvas(
                                    move |bounds, window, _| {
                                        prepaint
                                            .borrow_mut()
                                            .push(bounds.intersect(&window.content_mask().bounds))
                                    },
                                    move |bounds, _, window, _| {
                                        paint
                                            .borrow_mut()
                                            .push(bounds.intersect(&window.content_mask().bounds))
                                    },
                                )
                                .absolute()
                                .inset(px(-10.)),
                            )
                            .into_any_element()
                    })
                },
            ))
        });
        let expected = Bounds::new(point(px(8.), px(8.)), size(px(248.), px(118.)));
        assert_eq!(*masks.borrow(), vec![expected, expected], "reference={reference}");
    }
}

#[test]
fn hosted_grid_stretches_short_cards_to_the_tallest_item_without_changing_virtual_row_offsets() {
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    app.update(gpui_kit::init);
    let cx = app.add_empty_window();
    let mut expected = None;
    for reference in [true, false] {
        cx.update(|_, cx| Grid::<usize>::begin_regions(reference, cx));
        cx.draw(point(px(4.), px(8.)), size(px(504.), px(510.)), |_, _| {
            let grid = CardGrid::fit(504., 16., 2);
            div()
                .size_full()
                .child(grid.uniform_rows(4, px(242.), px(16.), |rows, _, cx| {
                    rows.render_cards(
                        Region::new("library", cx),
                        Some(rows.bounds.size.width),
                        |index, _| {
                            let height = [212., 246., 212., 219.][index];
                            Grid::track_region(
                                div().relative().flex().flex_col(),
                                &index,
                                None,
                                false,
                                false,
                                cx,
                            )
                            .child(div().h(px(height)).flex_none())
                            .child(div().absolute().bottom_0().right_0().size(px(20.)))
                            .into_any_element()
                        },
                    )
                }))
        });
        let sample = cx.update(|_, cx| {
            let (items, wrong) = Grid::<usize>::take(cx).unwrap();
            assert!(!wrong);
            items.into_iter().map(|i| i.bounds[1].bottom()).collect::<Vec<_>>()
        });
        if reference {
            assert_eq!(sample, [px(254.), px(254.), px(508.), px(508.)]);
            expected = Some(sample);
        } else {
            assert_eq!(expected.as_ref(), Some(&sample));
        }
    }
}

#[test]
fn hosted_grid_compact_rail_preserves_fixed_card_width_and_menu_position_at_fractional_scale() {
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    app.update(gpui_kit::init);
    let cx = app.add_empty_window();
    for (width, stage) in [(951.8, 953.), (949.5, 949.), (953., 953.)] {
        let mut expected = None;
        for reference in [true, false] {
            cx.update(|_, cx| Grid::<usize>::begin_regions(reference, cx));
            cx.draw(point(px(0.), px(0.)), size(px(stage), px(117.)), |_, cx| {
                let grid = CardGrid::fit(width, 19.2, 2);
                let cards = (0..2usize).map(|index| {
                    Grid::track_region(div(), &index, None, false, false, cx)
                        .w(px(grid.width))
                        .relative()
                        .flex_none()
                        .child(div().h(px(81.)))
                        .child(div().absolute().right_0().bottom_0().size(px(20.)))
                        .into_any_element()
                });
                let row = div().w_full().flex().gap_x(px(grid.gap));
                if reference {
                    row.children(cards)
                } else {
                    row.child(Region::new("cache", cx).rail(
                        px(0.),
                        grid.width,
                        None,
                        grid.gap,
                        cards.collect(),
                    ))
                }
            });
            let sample = cx.update(|_, cx| {
                let (items, wrong) = Grid::<usize>::take(cx).unwrap();
                assert!(!wrong);
                items.into_iter().map(|i| i.bounds[1].right()).collect::<Vec<_>>()
            });
            if reference {
                assert_eq!(sample.len(), 2);
                expected = Some(sample);
            } else {
                assert_eq!(expected.as_ref(), Some(&sample));
            }
        }
    }
}

#[test]
fn hosted_grid_keeps_tab_order_activation_and_focus_by_item_through_reflow() {
    use gpui_kit::{Context, Render, component::Root};

    struct Page {
        focus: CardFocus<usize>,
        columns: u16,
        opened: Vec<usize>,
    }
    impl Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let grid = CardGrid::fit(560., 10., self.columns);
            let cards = (1..=4).map(|id| {
                div()
                    .id(("link", id))
                    .h(px(90.))
                    .track_focus(&self.focus.handle(id, cx))
                    .on_click(cx.listener(move |page, _, _, _| page.opened.push(id)))
                    .into_any_element()
            });
            div()
                .w(px(560.))
                .flex()
                .flex_col()
                .child(div().id("before").size(px(10.)).track_focus(&self.focus.handle(0, cx)))
                .child(grid.region(Region::new("links", cx), px(6.), cards))
                .child(div().id("after").size(px(10.)).track_focus(&self.focus.handle(5, cx)))
        }
    }

    for reference in [true, false] {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let focus = CardFocus::default();
        let page = app.update(|cx| {
            Grid::<usize>::begin_regions(reference, cx);
            cx.new(|_| Page { focus: focus.clone(), columns: 2, opened: vec![] })
        });
        let (_, cx) = app.add_window_view(|window, cx| Root::new(page.clone(), window, cx));
        cx.run_until_parked();
        cx.update(|window, cx| focus.handle(0, cx).focus(window, cx));
        let press = |cx: &mut gpui::VisualTestContext, key: &str| {
            cx.simulate_keystrokes(key);
            cx.update(|window, cx| {
                let keystroke = gpui::Keystroke::parse_with_os(key, cx.platform_info().os).unwrap();
                window.dispatch_event(gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke }), cx);
            });
            cx.run_until_parked();
        };
        for (keys, id) in [
            ("tab", 1),
            ("tab", 2),
            ("enter", 2),
            ("tab", 3),
            ("tab", 4),
            ("tab", 5),
            ("shift-tab", 4),
            ("shift-tab", 3),
        ] {
            press(cx, keys);
            cx.update(|window, cx| {
                assert!(focus.handle(id, cx).is_focused(window), "reference={reference} {keys} {id}");
            });
        }
        page.update(cx, |page, cx| {
            assert_eq!(page.opened, [2], "reference={reference}");
            page.columns = 1;
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| assert!(focus.handle(3, cx).is_focused(window)));
        press(cx, "enter");
        page.update(cx, |page, _| assert_eq!(page.opened, [2, 3]));
    }
}

#[test]
fn hosted_grid_draws_nsh_content_in_the_native_control_in_the_first_frame() {
    use nsh_platform_gpui::ContentSlot;

    #[nsh_core::prelude::component]
    fn Projected() -> impl nsh_core::prelude::IntoElement {
        use nsh_core::prelude::*;
        view()
            .w_full()
            .h(px(60.))
            .child(native("host").w_full().h(px(60.)))
            .child(
                view()
                    .native_id("label")
                    .absolute()
                    .w_full()
                    .top_0()
                    .child(text("桌面标题").number_of_lines(2).line_height(px(16.))),
            )
    }

    struct Input(ContentSlot, Rc<Cell<bool>>);
    impl NativeComponent for Input {
        fn set_prop(&mut self, _: &str, _: Option<&JsonValue>, _: &mut Window, _: &mut App) {}
        fn render(&mut self, _: &mut Window, _: &mut App) -> Option<AnyElement> {
            let Input(slot, painted) = self;
            let slot = slot.clone();
            let painted = painted.clone();
            Some(
                div()
                    .pt(px(13.))
                    .child(
                        gpui::canvas(
                            |_, _, _| (),
                            move |bounds, _, window, cx| {
                                assert_eq!(bounds.top(), px(17.));
                                painted.set(slot.paint(bounds, None, window, cx));
                            },
                        )
                        .w_full()
                        .h(px(35.)),
                    )
                    .into_any_element(),
            )
        }
    }
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    app.update(gpui_kit::init);
    let cx = app.add_empty_window();
    let painted = Rc::new(Cell::new(false));
    cx.draw(point(px(4.), px(4.)), size(px(215.), px(60.)), |window, cx| {
        let painted = painted.clone();
        cx.new(|cx| {
            let host = AppView::new(AppOptions::default(), window, cx).fit_content_height(window);
            let slot = ContentSlot::new("label");
            host.bind_slot(&slot);
            host.register_component(
                "host",
                Rc::new(move |_| Box::new(Input(slot.clone(), painted.clone()))),
            );
            host.load(nsh_platform_gpui::App::Rust(Root::of::<Projected>()));
            host
        })
        .into_any_element()
    });
    assert!(painted.get());
}

#[test]
fn hosted_grid_rail_paints_real_nsh_labels_without_moving_the_cover_at_two_sizes() {
    use crate::ui::page::MediaRail;
    use gpui_kit::{Context, Render, component::Root};

    struct Rail(ScrollHandle, f32);
    impl Render for Rail {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let grid = CardGrid::fit(652., 16. * self.1, 3);
            let rail = MediaRail::from_grid(grid, self.1, &self.0, 3);
            div().w(px(652.)).child(rail.region_items(
                Region::new("titles", cx),
                cx,
                |_, index, width, slot, cx| {
                    let cover = Grid::track_region(div(), &index, None, false, false, cx)
                        .child(div().size_full());
                    let subtitle = if index == 0 {
                        String::new()
                    } else {
                        "创作者".to_string()
                    };
                    Some(
                        slot.media_card(
                            ("rail", index),
                            "视频标题",
                            subtitle,
                            cover,
                            width,
                            Palette::DARK,
                        )
                        .into_any_element(),
                    )
                },
            ))
        }
    }

    for scale in [1., 1.2] {
        let mut expected = None;
        for reference in [true, false] {
            let mut app = TestAppContext::build(TestDispatcher::new(0), None);
            app.update(gpui_kit::init);
            let (_, cx) = app.add_window_view(|window, cx| {
                Grid::<usize>::begin_titles(reference, cx);
                let rail = cx.new(|_| Rail(ScrollHandle::new(), scale));
                Root::new(rail, window, cx)
            });
            cx.run_until_parked();
            let items = cx.update(|_, cx| {
                let (items, wrong) = Grid::<usize>::take(cx).unwrap();
                assert!(!wrong);
                assert_eq!(items.len(), 3);
                items
            });
            if reference {
                expected = Some(items);
            } else {
                assert!(expected.as_ref() == Some(&items));
            }
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn hosted_grid_updates_titles_and_owners_in_the_same_view_before_paint() {
    use gpui_kit::{Context, Render};

    struct Feed {
        first: usize,
        count: usize,
        mounted: Rc<Cell<Option<gpui::EntityId>>>,
    }
    impl Render for Feed {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let grid = CardGrid::fit(512., 12., 2);
            let tile = VideoTile::feed(grid.width, 1., window);
            let first = self.first;
            let mounted = self.mounted.clone();
            let region = Region::new("feed", cx);
            div().w(px(512.)).h(px(400.)).child(grid.uniform_rows(
                self.count,
                px(80.),
                px(10.),
                move |rows, _, cx| {
                    rows.render_titles(region.clone(), |i, _, slot| {
                        let mounted = mounted.clone();
                        let label = "X".repeat(first + 1);
                        let owner = "V".repeat(10 - first / 2);
                        let (title, owner) =
                            slot.render_with_owner(tile, &label, tile.title_line, &owner, || {
                                label.clone()
                            });
                        let cell = div().on_children_prepainted(move |_, window, _| {
                            mounted.set(Some(window.current_view()))
                        });
                        Grid::track_region(div(), &(first + i), None, false, false, cx)
                            .child(cell.h(tile.title_line).child(title))
                            .child(tile.metadata(Palette::DARK, owner))
                            .into_any_element()
                    })
                },
            ))
        }
    }
    #[cfg(target_os = "linux")]
    let system = gpui_renderer_wgpu::CosmicTextSystem::new("sans-serif");
    #[cfg(target_os = "macos")]
    let system = gpui_platform_macos::AppleTextSystem::new();
    let mut app = TestAppContext::build_with_text_system(TestDispatcher::new(0), None, Arc::new(system));
    app.update(gpui_kit::init);
    let mounted = Rc::new(Cell::new(None));
    let (feed, cx) = app.add_window_view(|_, cx| {
        Grid::<usize>::begin_owners(false, cx);
        Feed { first: 0, count: 4, mounted: mounted.clone() }
    });
    let initial = mounted.get().unwrap();
    for (first, count) in [(2, 4), (4, 6), (8, 3), (0, 4)] {
        feed.update(cx, |feed, cx| {
            feed.first = first;
            feed.count = count;
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let scene = window.rendered_scene();
            assert_eq!(
                scene.monochrome_sprites.len() + scene.subpixel_sprites.len(),
                count * (first + 1 + 10 - first / 2)
            );
            let (items, wrong) = Grid::<usize>::take(cx).unwrap();
            assert!(!wrong);
            assert_eq!(mounted.get(), Some(initial));
            assert!(items.iter().map(|item| item.target).eq(first..first + count));
        });
    }
}
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn hosted_grid_measures_compact_labels_inside_the_remaining_row_width() {
    use crate::ui::page::MediaLayout;
    use gpui_kit::{Context, Render};

    struct Compact {
        width: f32,
    }

    impl Render for Compact {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let region = Region::new("compact", cx);
            let width = self.width;
            let cards = (0..2).map(|i| {
                let slot = region.title(i);
                let text = match i {
                    0 if width < 320. => "",
                    0 => "Short",
                    _ => "A long 标题 AV 0123456789，需要换行 when the cover and the menu occupy the same row.",
                };
                let metadata = "Creator name and playback status that must fit on a single line";
                let (title, status) = slot.row_labels(text, metadata, Palette::DARK, MediaLayout::List);
                div()
                    .flex()
                    .items_center()
                    .w(px(width))
                    .flex_none()
                    .p_2()
                    .child(div().w(px(121.)).h(px(63.)).flex_none())
                    .child(Grid::track_region(div(), &i, None, false, false, cx)
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_sm().font_weight(Palette::DARK.title_weight()).line_clamp(2).child(title))
                        .child(div().text_xs().truncate().child(status)))
                    .child(div().w(px(40.)).flex_none())
                    .into_any_element()
            }).collect::<Vec<_>>();
            let row = div().w(px(2. * width + 13.)).flex_none().flex().gap_x(px(13.));
            div().flex().flex_col().child(if region.is_reference() {
                row.children(cards)
            } else {
                row.child(region.rail(px(0.), width, None, 13., cards))
            })
        }
    }

    #[cfg(target_os = "linux")]
    let system = gpui_renderer_wgpu::CosmicTextSystem::new("sans-serif");
    #[cfg(target_os = "macos")]
    let system = gpui_platform_macos::AppleTextSystem::new();
    let mut app = TestAppContext::build_with_text_system(TestDispatcher::new(0), None, Arc::new(system));
    app.update(gpui_kit::init);
    let (page, cx) = app.add_window_view(|_, cx| {
        Grid::<usize>::begin_titles(true, cx);
        Compact { width: 360. }
    });
    for width in [362., 441.5, 356.25, 356.75, 317., 362.] {
        let mut baseline = None;
        for reference in [true, false] {
            page.update(cx, |page, cx| {
                page.width = width;
                Grid::<usize>::begin_titles(reference, cx);
                cx.notify();
            });
            let sample = cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                let (items, wrong) = Grid::<usize>::take(cx).unwrap();
                assert!(!wrong, "width={width}");
                assert_eq!(items.len(), 2);
                let bounds = items
                    .iter()
                    .flat_map(|item| item.bounds.iter().copied())
                    .collect::<Vec<_>>();
                let scene = window.rendered_scene();
                let glyphs = scene
                    .monochrome_sprites
                    .iter()
                    .map(|s| (s.bounds, s.color))
                    .chain(scene.subpixel_sprites.iter().map(|s| (s.bounds, s.color)))
                    .collect::<Vec<_>>();
                assert!(!glyphs.is_empty());
                assert!(bounds[0].size.height < bounds[2].size.height);
                (bounds, glyphs)
            });
            if reference {
                baseline = Some(sample);
            } else {
                let (bounds, glyphs) = baseline.take().unwrap();
                assert_eq!(bounds, sample.0, "width={width}");
                assert_eq!(glyphs.len(), sample.1.len(), "width={width}");
                for (index, (left, right)) in glyphs.iter().zip(&sample.1).enumerate() {
                    assert_eq!(left, right, "width={width} glyph={index}");
                }
            }
        }
    }
}

#[test]
fn centered_rail_preserves_the_menu_icon_on_an_odd_device_pixel() {
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    app.update(gpui_kit::init);
    let cx = app.add_empty_window();
    for height in [440., 440.5, 441., 442.5] {
        let mut expected = None;
        for reference in [true, false] {
            cx.update(|_, cx| Grid::<usize>::begin_regions(reference, cx));
            cx.draw(point(px(0.), px(0.)), size(px(560.), px(height)), |_, cx| {
                let menu = Grid::track_region(div(), &0usize, None, false, false, cx)
                    .absolute()
                    .right_0()
                    .bottom_0()
                    .size(px(40.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().size(px(15.5)));
                let card = div()
                    .relative()
                    .w(px(412.))
                    .flex_none()
                    .child(div().h(px(346.5)))
                    .child(menu)
                    .into_any_element();
                let row = div().w(px(412.)).flex_none();
                let row = if reference {
                    row.flex().child(card)
                } else {
                    row.child(Region::new("centered", cx).rail(px(0.), 412., None, 0., vec![card]))
                };
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .child(row)
            });
            let bounds = cx.update(|_, cx| {
                let (items, wrong) = Grid::<usize>::take(cx).unwrap();
                assert!(!wrong);
                items[0].bounds[0]
            });
            if reference {
                expected = Some(bounds);
            } else {
                assert_eq!(expected, Some(bounds), "stage height {height}");
            }
        }
    }
}

#[test]
fn favorite_resources_keep_custom_row_spacing_in_grid_and_list_layouts() {
    use gpui_kit::{Context, Render};
    fn resource(i: usize, height: Pixels, cx: &App) -> AnyElement {
        Grid::track_region(div().relative().w_full().h(height).px_2(), &i, None, false, false, cx)
            .child(div().absolute().inset_0())
            .child(div().w_full().aspect_ratio(16. / 9.))
            .child(div().absolute().size(px(9.5)).right_0().top_0())
            .into_any_element()
    }

    struct Resources {
        columns: u16,
        reference: bool,
    }
    impl Render for Resources {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let grid = CardGrid::fit(272.5, 12., self.columns);
            let gap = if self.columns == 1 { px(grid.gap) } else { px(30.) };
            let height = px(89.);
            let stage = div().w(px(272.5)).h(px(470.));
            if self.reference {
                stage.child(grid.items_with_row_gap(4, height, gap, cx, move |_, i, cx| {
                    Some(resource(i, height, cx))
                }))
            } else {
                stage.child(grid.region_items_with_row_gap(
                    Region::new("resources", cx),
                    4,
                    height,
                    gap,
                    cx,
                    move |_, i, _, cx| Some(resource(i, height, cx)),
                ))
            }
        }
    }
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    app.update(gpui_kit::init);
    let (view, cx) = app.add_window_view(|_, cx| {
        Grid::<usize>::begin_regions(true, cx);
        Resources { columns: 2, reference: true }
    });
    for columns in [2, 1, 2] {
        let mut reference_items = None;
        for reference in [true, false] {
            view.update(cx, |view, cx| {
                Grid::<usize>::begin_regions(reference, cx);
                view.reference = reference;
                view.columns = columns;
                cx.notify();
            });
            cx.run_until_parked();
            let items = cx.update(|_, cx| {
                let (items, wrong) = Grid::<usize>::take(cx).unwrap();
                assert!(!wrong);
                assert_eq!(Grid::<usize>::region_count(cx), usize::from(!reference));
                items.into_iter().map(|item| item.bounds).collect::<Vec<_>>()
            });
            assert_eq!(items.len(), 4);
            assert_eq!(
                items[usize::from(columns)][0].top() - items[0][0].bottom(),
                px(if columns == 1 { 12. } else { 30. })
            );
            if reference {
                reference_items = Some(items);
            } else {
                assert_eq!(reference_items, Some(items));
            }
        }
    }
}

#[test]
fn constrained_media_rows_keep_their_minimum_height_when_text_is_taller() {
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    app.update(gpui_kit::init);
    let cx = app.add_empty_window();
    let mut expected = None;
    for reference in [true, false] {
        cx.update(|_, cx| Grid::<usize>::begin_regions(reference, cx));
        cx.draw(point(px(0.), px(0.)), size(px(564.), px(300.)), |_, _| {
            let grid = CardGrid::fit(564., 0., 1);
            div()
                .size_full()
                .child(grid.uniform_rows(3, px(96.), px(0.), |rows, _, cx| {
                    rows.render_cards(
                        Region::media_rows("compact", crate::ui::page::MediaLayout::List, cx),
                        Some(rows.bounds.size.width),
                        |index, _| {
                            let height = if index == 1 { 100. } else { 82. };
                            Grid::track_region(
                                div().relative().flex().items_center().min_h(px(96.)),
                                &index,
                                None,
                                false,
                                false,
                                cx,
                            )
                            .child(div().absolute().inset_0())
                            .child(div().w(px(112.)).h(px(62.)).flex_none())
                            .child(div().w(px(210.)).h(px(height)).flex_none())
                            .into_any_element()
                        },
                    )
                }))
        });
        let result = cx.update(|_, cx| {
            let (items, wrong) = Grid::<usize>::take(cx).unwrap();
            assert!(!wrong);
            items
                .into_iter()
                .map(|item| (item.bounds[0].size.height, item.bounds[1].origin.y))
                .collect::<Vec<_>>()
        });
        if reference {
            assert_eq!(result[1], (px(96.), px(113.)));
            expected = Some(result);
        } else {
            assert_eq!(expected, Some(result));
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn one_region_projects_the_virtual_list_visible_rows_before_layout() {
    use crate::ui::page::MediaLayout;
    use gpui_kit::{Context, ListAlignment, ListOffset, ListState, Render, component::Root};

    struct Page {
        list: ListState,
        changes: usize,
        seen: RefCell<Vec<usize>>,
        mounted: Rc<Cell<Option<gpui::EntityId>>>,
    }
    impl Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let mounted = self.mounted.clone();
            let list = Region::new("entries", cx).virtual_list(
                "entries",
                &self.list,
                cx,
                move |view, i, region, cx| {
                    view.seen.borrow_mut().push(i);
                    let title = format!("entry-{i:05}-{}", "A".repeat(i % 4 + 1 + view.changes));
                    let accessible = title.clone();
                    let (label, status) =
                        region
                            .title(i)
                            .row_labels(&title, "V", Palette::DARK, MediaLayout::List);
                    let mounted = mounted.clone();
                    let title = div()
                        .text_sm()
                        .font_weight(Palette::DARK.title_weight())
                        .line_clamp(2)
                        .child(label)
                        .on_children_prepainted(move |_, window, _| {
                            mounted.set(Some(window.current_view()));
                        });
                    Some(
                        Grid::track_region(div(), &i, None, false, false, cx)
                            .id(("entry", i))
                            .role(gpui::accesskit::Role::Link)
                            .aria_label(accessible)
                            .h(px(if i % 3 == 0 { 68. } else { 51. }))
                            .w_full()
                            .child(title)
                            .child(div().text_xs().truncate().child(status))
                            .into_any_element(),
                    )
                },
            );
            div().w(px(370.)).h(px(230.)).flex().flex_col().child(list)
        }
    }
    let mut original = Vec::new();
    for reference in [true, false] {
        #[cfg(target_os = "linux")]
        let system = gpui_renderer_wgpu::CosmicTextSystem::new("sans-serif");
        #[cfg(target_os = "macos")]
        let system = gpui_platform_macos::AppleTextSystem::new();
        let mut app =
            TestAppContext::build_with_text_system(TestDispatcher::new(0), None, Arc::new(system));
        app.update(gpui_kit::init);
        let mounted = Rc::new(Cell::new(None));
        let page = app.update(|cx| {
            Grid::<usize>::begin_titles(reference, cx);
            cx.new(|_| Page {
                list: ListState::new(10000, ListAlignment::Top, px(60.)),
                changes: 0,
                seen: RefCell::default(),
                mounted: mounted.clone(),
            })
        });
        let (_, cx) = app.add_window_view(|window, cx| Root::new(page.clone(), window, cx));
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        let host = mounted.get().unwrap();
        cx.update(|window, cx| window.blur(cx));
        cx.simulate_click(point(px(150.), px(48.)), Default::default());
        cx.run_until_parked();
        let focus = cx.update(|window, cx| window.focused(cx).is_some());
        assert!(!focus, "click below the caption, reference={reference}");
        for (step, (start, changes)) in [(0, 0), (7700, 1), (7701, 1), (7701, 2), (9999, 0), (0, 3)]
            .into_iter()
            .enumerate()
        {
            page.update(cx, |v, cx| {
                v.changes = changes;
                v.seen.get_mut().clear();
                v.list.scroll_to(ListOffset { item_ix: start, offset_in_item: px(0.) });
                cx.notify();
            });
            cx.run_until_parked();
            let sample = cx.update(|window, cx| {
                let view = page.read(cx);
                let seen = view.seen.borrow();
                assert!(
                    seen.contains(&start) && seen.iter().all(|i| i.abs_diff(start) < 18),
                    "{start} {seen:?}"
                );
                drop(seen);
                let (items, wrong) = Grid::<usize>::take(cx).unwrap();
                assert!(!wrong, "step={step}");
                assert_eq!(Grid::<usize>::region_count(cx), usize::from(!reference));
                assert_eq!(mounted.get(), Some(host));
                assert!(reference || Grid::<usize>::painted_title_count(cx) > 0);
                let tree = window.debug_a11y_tree_json().unwrap();
                let mut names = tree
                    .split("entry-")
                    .skip(1)
                    .map(|s| s.split('"').next().unwrap().to_owned())
                    .collect::<Vec<_>>();
                names.sort();
                assert!(!names.is_empty());
                let scene = window.rendered_scene();
                let glyphs = scene
                    .monochrome_sprites
                    .iter()
                    .map(|s| s.bounds)
                    .chain(scene.subpixel_sprites.iter().map(|s| s.bounds))
                    .collect::<Vec<_>>();
                assert!(!glyphs.is_empty());
                (
                    items
                        .into_iter()
                        .map(|item| (item.target, item.bounds))
                        .collect::<Vec<_>>(),
                    names,
                    glyphs,
                )
            });
            if reference {
                original.push(sample);
            } else {
                assert_eq!(sample.0, original[step].0, "row bounds at {step}");
                assert_eq!(sample.1, original[step].1, "accessibility labels at {step}");
                assert_eq!(sample.2, original[step].2, "glyphs at {step}");
            }
        }
    }
}
