use std::{collections::HashMap, sync::Arc, time::Instant};

use gpui_kit::{App, AppContext, Asset, Entity, Global, RenderImage, Window};

const INACTIVE_BYTES: usize = 8 * 1024 * 1024;

pub(crate) trait ImageAsset: Asset<Source: Eq> {
    fn image(output: &Self::Output) -> Option<&Arc<RenderImage>>;
}

struct Entry {
    in_scene: Entity<()>,
    used: Instant,
}

pub(crate) struct ImageCache<A: ImageAsset> {
    entries: HashMap<A::Source, Entry>,
    trim_scheduled: bool,
}

impl<A: ImageAsset> Global for ImageCache<A> {}

impl<A: ImageAsset> ImageCache<A> {
    pub(crate) fn load(source: &A::Source, window: &mut Window, cx: &mut App) -> Option<A::Output> {
        if !cx.has_global::<Self>() {
            cx.set_global(Self {
                entries: HashMap::new(),
                trim_scheduled: false,
            });
            cx.on_window_closed(|cx, _| Self::schedule_trim(cx))
                .detach();
        }
        if !cx.global::<Self>().entries.contains_key(source) {
            let in_scene = cx.new(|_| ());
            cx.global_mut::<Self>().entries.insert(
                source.clone(),
                Entry {
                    in_scene,
                    used: Instant::now(),
                },
            );
            Self::schedule_trim(cx);
        }
        let entry = cx.global_mut::<Self>().entries.get_mut(source).unwrap();
        entry.used = Instant::now();
        let in_scene = entry.in_scene.clone();
        in_scene.read(cx);
        window.use_asset::<A>(source, cx)
    }

    pub(crate) fn schedule_trim(cx: &mut App) {
        if !cx.has_global::<Self>() || cx.global::<Self>().trim_scheduled {
            return;
        }
        cx.global_mut::<Self>().trim_scheduled = true;
        cx.defer(Self::trim);
    }

    fn trim(cx: &mut App) {
        let cache = cx.global_mut::<Self>();
        cache.trim_scheduled = false;
        let mut inactive = cx
            .global::<Self>()
            .entries
            .iter()
            .filter(|(_, entry)| !cx.is_read_without_view(entry.in_scene.entity_id()))
            .map(|(source, entry)| (entry.used, source.clone()))
            .collect::<Vec<_>>();
        inactive.sort_unstable_by_key(|(used, _)| std::cmp::Reverse(*used));
        let mut remaining = INACTIVE_BYTES;
        for (_, source) in inactive {
            let output = cx.fetch_asset::<A>(&source);
            let image = output.as_ref().and_then(A::image);
            if let Some(image) = image {
                let bytes = (0..image.frame_count())
                    .filter_map(|index| image.as_bytes(index))
                    .map(<[u8]>::len)
                    .sum();
                if let Some(left) = remaining.checked_sub(bytes) {
                    remaining = left;
                    continue;
                }
            }
            Self::remove(&source, image, None, cx);
        }
    }

    pub(crate) fn clear(window: &mut Window, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let sources = cx
            .global::<Self>()
            .entries
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        for source in sources {
            let output = cx.fetch_asset::<A>(&source);
            Self::remove(
                &source,
                output.as_ref().and_then(A::image),
                Some(window),
                cx,
            );
        }
    }

    fn remove(
        source: &A::Source,
        image: Option<&Arc<RenderImage>>,
        window: Option<&mut Window>,
        cx: &mut App,
    ) {
        cx.global_mut::<Self>().entries.remove(source);
        cx.remove_asset::<A>(source);
        if let Some(image) = image {
            cx.drop_image(image.clone(), window);
        }
    }
}
