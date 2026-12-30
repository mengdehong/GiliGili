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

#[component]
fn PhonePreview() -> impl IntoElement {
    let ctx = computed(|| ControlStyle {
        layout: crate::tokens::ControlLayout::Phone,
        ..Default::default()
    });
    let preview = signal(Preview {
        folders: vec![],
        following: vec![(
            std::num::NonZeroU64::MIN,
            "测试".into(),
            Some("https://i0.hdslb.com/face.jpg".into()),
        )],
    });
    let viewport = element_ref();
    view()
        .element_ref(&viewport)
        .size_full()
        .child(
            view()
                .test_id("folders")
                .flex_none()
                .h(px(300.))
                .on_press(move || {
                    preview.update(|p| {
                        p.folders
                            .push((std::num::NonZeroU64::MIN, "收藏".into(), 1))
                    });
                }),
        )
        .child(Preview::render(
            preview,
            ctx,
            Some(viewport),
            |_, tile, _| tile,
        ))
}

#[test]
fn phone_preview_waits_for_visible_avatars_and_keeps_them_when_folders_arrive()
-> Result<(), &'static str> {
    use crate::test_support::node;
    let mut core = Core::new(ApproxTextEngine, Size::new(px(390.), px(250.)));
    core.mount_root(&Root::of::<PhonePreview>());
    let first = core.commit().ok_or("initial")?;
    let folders = node(&first, "folders").ok_or("folders")?;
    let image = |batch: &nsh_core::MountBatch| {
        batch.items.iter().find_map(|item| match item {
            MountItem::Image {
                id,
                source: Some(source),
                ..
            } if source.uri.starts_with("https:") => Some(*id),
            _ => None,
        })
    };
    assert!(image(&first).is_none());
    core.set_viewport(Size::new(px(390.), px(800.)));
    let visible = core.commit().ok_or("visible")?;
    let avatar = image(&visible).ok_or("avatar")?;
    core.component_event(folders, EventKind::Press, &EventPayload::None);
    let updated = core.commit().ok_or("folders loaded")?;
    assert!(image(&updated).is_none());
    assert!(
        !updated
            .items
            .iter()
            .any(|item| matches!(item, MountItem::Delete{id} if *id==avatar))
    );
    Ok(())
}
