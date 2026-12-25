use super::{favorites::*, mine::*, tokens::ControlStyle};
use nsh_core::{
    ApproxTextEngine, Core, EventKind, EventPayload, MountItem, element::Root, prelude::*,
};

#[test]
fn directory_preserves_room_for_detail_and_batch_respects_ownership() {
    assert_eq!(sidebar_width(639.), 0.);
    assert_eq!(sidebar_width(640.), 168.);
    assert_eq!(sidebar_width(1500.), 228.);
    assert_eq!(batch_actions(false, true), [BatchAction::Copy]);
    assert_eq!(batch_actions(true, false), [BatchAction::Remove]);
    assert_eq!(
        batch_actions(true, true),
        [BatchAction::Copy, BatchAction::Move, BatchAction::Remove]
    );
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
        .child(text(move || result.get()))
}
#[test]
fn folder_selection_and_privacy() -> Result<(), &'static str> {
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
    let mut press = |label: &str| -> Result<_, &'static str> {
        core.component_event(find(label)?, EventKind::Press, &EventPayload::None);
        core.commit().ok_or("missing action")
    };
    assert!(press("旅行")?.items.iter().any(
        |item| matches!(item,MountItem::ViewProps{props,..} if props.accessibility.state.selected)
    ));
    press("公开收藏夹")?;
    assert!(
        press("保存")?
            .items
            .iter()
            .any(|item| matches!(item,MountItem::Text{text,..} if text.text=="saved"))
    );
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
