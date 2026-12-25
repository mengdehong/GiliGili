use super::{favorites::*, library_list::Batch, mine::*, relations::*, tokens::ControlStyle};
use nsh_core::{
    ApproxTextEngine, Core, EventKind, EventPayload, MountItem, element::Root, prelude::*,
};

#[test]
fn directory_preserves_room_for_detail_and_batch_respects_ownership() {
    assert_eq!(sidebar_width(639., 1.), 0.);
    assert_eq!(sidebar_width(1280., 2.), 336.);
    assert_eq!(sidebar_width(1500., 1.), 228.);
    assert_eq!(batch_actions(false, true), [BatchAction::Copy]);
    assert_eq!(batch_actions(true, false), [BatchAction::Remove]);
    assert_eq!(
        batch_actions(true, true),
        [BatchAction::Copy, BatchAction::Move, BatchAction::Remove]
    );
}

#[test]
fn relation_filters_and_account_actions_match_visible_scope() {
    assert_eq!(Filter::Fans(false).labels(), ["全部", "互相关注"]);
    assert_eq!(Filter::Following(true).labels(), ["最近关注", "最常访问"]);
    assert_eq!(ConnectionAction::Group.label(), "设置分组");
    assert_eq!(ConnectionAction::Unblock.label(), "解除拉黑");
}

#[test]
fn hub_strips_omit_unavailable_content() {
    assert_eq!(strips(false, None, true), [Rail::History, Rail::Downloads]);
    assert_eq!(
        strips(true, Some(Rail::Likes), false),
        [Rail::History, Rail::Later, Rail::Likes]
    );
}

#[component]
fn Panels() -> impl IntoElement {
    let ctx = computed(ControlStyle::default);
    let selected = signal(false);
    let public = signal(false);
    let result = signal(String::new());
    view()
        .size_full()
        .child(dynamic(move || {
            DirectoryRow {
                title: "旅行".into(),
                count: Some(3),
                expanded: None,
                selected: selected.get(),
                enabled: true,
            }
            .render(ctx, 38., || false, move || selected.set(true))
        }))
        .child(folder_form(
            ctx,
            view(),
            view(),
            move || public.get(),
            || false,
            move || public.get(),
            move |event| match event {
                FolderAction::Privacy => public.set(true),
                FolderAction::Save => result.set("saved".into()),
            },
        ))
        .child(batch_bar(
            ctx,
            Batch {
                loaded: 3,
                selected: 1,
                busy: false,
            },
            true,
            view(),
            move |action| {
                if action == crate::favorites::Selection::Remove {
                    result.set("remove".into())
                }
            },
        ))
        .child(connection_tabs(
            ctx,
            false,
            [None, None],
            false,
            move |fans| {
                if fans {
                    result.set("fans".into())
                }
            },
        ))
        .child(blacklist_tabs(ctx, BlacklistTab::Local, move |tab| {
            if tab == BlacklistTab::Search {
                result.set("search".into())
            }
        }))
        .child(
            ReviewRow {
                author: "影评人".into(),
                stars: Some(4),
                content: "推荐".into(),
                ..Default::default()
            }
            .render(1.),
        )
        .child(text(move || result.get()))
}
#[test]
fn folder_selection_privacy_batch_tabs_and_reviews() -> Result<(), &'static str> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(780.),
            height: px(990.),
        },
    );
    core.mount_root(&Root::of::<Panels>());
    let frame = core.commit().ok_or("initial")?;
    let find = |label: &str| {
        frame
            .items
            .iter()
            .find_map(|item| match item {
                MountItem::ViewProps { id, props }
                    if props.accessibility.label.as_deref() == Some(label) =>
                {
                    Some(*id)
                }
                _ => None,
            })
            .ok_or("missing control")
    };
    assert!(
        frame
            .items
            .iter()
            .any(|item| matches!(item,MountItem::Text{text,..} if text.text=="★★★★☆"))
    );
    let mut press = |label: &str| -> Result<_, &'static str> {
        core.component_event(find(label)?, EventKind::Press, &EventPayload::None);
        core.commit().ok_or("missing action")
    };
    assert!(press("旅行")?.items.iter().any(
        |item| matches!(item,MountItem::ViewProps{props,..} if props.accessibility.state.selected)
    ));
    press("公开收藏夹")?;
    for (label, expected) in [
        ("保存", "saved"),
        ("移除", "remove"),
        ("粉丝", "fans"),
        ("仅搜索", "search"),
    ] {
        assert!(
            press(label)?
                .items
                .iter()
                .any(|item| matches!(item,MountItem::Text{text,..} if text.text==expected)),
            "{label}"
        );
    }
    Ok(())
}

#[test]
fn preview_focus_tracks_folder_and_creator_identity() {
    let id = std::num::NonZeroU64::MIN;
    let preview = Preview {
        folders: vec![(id, "合集".into(), 1)],
        following: vec![(id, "作者".into(), None)],
    };
    assert_eq!(
        preview.lines(),
        [
            vec![Entry::Folder(id), Entry::AllFolders],
            vec![Entry::Creator(id), Entry::AllFollowing]
        ]
    );
    assert_ne!(Entry::Folder(id).id(), Entry::Creator(id).id());
}

#[component]
fn TaskFixture() -> impl IntoElement {
    let mut item = TaskItem::default();
    item.row.title = "第一集".into();
    let rows = signal(vec![(73, item)]);
    let answer = signal(String::new());
    view()
        .size_full()
        .child(text(move || answer.get()))
        .child(download_tasks(
            computed(ControlStyle::default),
            rows,
            signal(0),
            |n| n.to_string(),
            move |id, event| {
                if event == TaskAction::Activate {
                    answer.set(format!("继续 {id}"));
                    rows.update(|items| items[0].1.selected = Some(false));
                } else if event == TaskAction::Toggle {
                    answer.set(format!("选中 {id}"));
                }
            },
        ))
}

#[test]
fn queue_row_dispatches_the_same_key_in_batch_mode() -> Result<(), &'static str> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(760.),
            height: px(520.),
        },
    );
    core.mount_root(&Root::of::<TaskFixture>());
    let mut frame = core.commit().ok_or("initial")?;
    for (name, expected) in [("download-0", "继续 73"), ("☐ 第一集", "选中 73")] {
        let id = frame
            .items
            .iter()
            .find_map(|item| match item {
                MountItem::ViewProps { id, props }
                    if props.test_id.as_deref() == Some(name)
                        || props.accessibility.label.as_deref() == Some(name) =>
                {
                    Some(*id)
                }
                _ => None,
            })
            .ok_or("queue button")?;
        core.component_event(id, EventKind::Press, &EventPayload::None);
        frame = core.commit().ok_or("activate")?;
        assert!(
            frame
                .items
                .iter()
                .any(|item| matches!(item,MountItem::Text{text,..} if text.text==expected))
        );
    }
    Ok(())
}
