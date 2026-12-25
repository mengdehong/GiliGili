use std::{cell::OnceCell, sync::Mutex};

use super::*;

const UPDATE: &str = "giligili.list-labels";

struct Entry {
    key: usize,
    epoch: u64,
    caption: Option<Arc<Caption>>,
}

#[derive(Default)]
struct Slots {
    epoch: u64,
    entries: Vec<Entry>,
    dirty: bool,
}

#[derive(Clone, Default)]
pub(super) struct Pool(Arc<Mutex<Slots>>);

impl Pool {
    fn slots(&self) -> std::sync::MutexGuard<'_, Slots> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn index(&self, key: usize) -> usize {
        let mut slots = self.slots();
        let epoch = slots.epoch;
        let entries = &mut slots.entries;
        if let Some(index) = entries.iter().position(|slot| slot.key == key) {
            entries[index].epoch = epoch;
            return index;
        }
        let next = Entry { key, epoch, caption: None };
        if let Some(index) = entries.iter().position(|slot| slot.epoch + 1 < epoch) {
            entries[index] = next;
            index
        } else {
            entries.push(next);
            entries.len() - 1
        }
    }

    fn update(&self, captions: Captions) -> bool {
        let mut slots = self.slots();
        for (index, caption) in captions {
            let entry = &mut slots.entries[index];
            if entry.caption.as_deref() != Some(&caption) {
                entry.caption = Some(Arc::new(caption));
                slots.dirty = true;
            }
        }
        slots.dirty
    }

    fn read(&self) -> Vec<(usize, Arc<Caption>)> {
        let mut slots = self.slots();
        slots.dirty = false;
        slots
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, slot)| Some((i, slot.caption.clone()?)))
            .collect()
    }
}

pub(super) fn layout(pool: Arc<Pool>) -> nsh_core::element::View {
    use nsh_core::prelude::*;
    let values = signal(pool.read());
    on_host_event(UPDATE, move |_| values.set(pool.read()));
    let labels = each(
        values,
        |(i, _)| *i,
        |entry, _| {
            dynamic(move || {
                let (index, caption) = entry.get();
                caption.content(index)
            })
        },
    );
    view()
        .w_full()
        .h_full()
        .child(
            native(content::CARD)
                .prop("index", JsonValue::from(0))
                .w_full()
                .h_full(),
        )
        .child(
            view()
                .absolute()
                .left_0()
                .top_0()
                .w_full()
                .pointer_events(PointerEvents::None)
                .child(labels),
        )
}

struct Binding {
    app: gpui::WeakEntity<AppView>,
    pool: Pool,
}

#[derive(Clone, Default)]
pub(super) struct Live(Rc<OnceCell<Binding>>);

impl Live {
    pub(super) fn bind(&self, app: &Entity<AppView>, pool: &Pool) {
        self.0.get_or_init(|| {
            pool.slots().epoch += 1;
            Binding { app: app.downgrade(), pool: pool.clone() }
        });
    }

    pub(super) fn index(&self, key: usize) -> usize {
        self.0.get().map_or(key, |binding| binding.pool.index(key))
    }

    fn project(&self, labels: Labels, cx: &App) {
        if labels.slots.is_empty() {
            return;
        }
        let Some(Binding { app, pool }) = self.0.get() else {
            return;
        };
        let Some(view) = app.upgrade() else { return };
        let host = view.read(cx);
        for slot in &labels.slots {
            host.bind_slot(slot);
        }
        if pool.update(labels.captions) && host.send_host_event_now(UPDATE, JsonValue::Null).is_err() {
            eprintln!("NSH 列表文字更新失败");
        }
    }
}

impl Region {
    pub fn virtual_list<V: 'static>(
        mut self,
        id: &'static str,
        state: &gpui::ListState,
        cx: &gpui::Context<V>,
        row: impl Fn(&V, usize, &Region, &gpui::Context<V>) -> Option<AnyElement> + 'static,
    ) -> Div {
        if !self.is_reference() {
            self.live = Some(Live::default());
        }
        let region = self.clone();
        let list = crate::ui::virtual_list(id, state, cx, move |view, index, cx| {
            let item = row(view, index, &region, cx);
            if let Some(live) = &region.live {
                live.project(region.labels.take(), cx);
            }
            item
        });
        if self.is_reference() {
            return list;
        }
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(self.host(Layout::Viewport, vec![list.size_full().into_any_element()]))
    }
}

#[test]
fn scrolling_reuses_slots_and_keeps_changes_pending_until_consumed() {
    let pool = Pool::default();
    for page in 0..100 {
        pool.slots().epoch += 1;
        let mut captions = Captions::new();
        for key in page * 8..page * 8 + 8 {
            let index = pool.index(key);
            assert_eq!(index, pool.index(key));
            assert!(index < 16);
            captions.insert(
                index,
                Caption::Pair {
                    layout: super::title::PairLayout::Rail,
                    title: key.to_string(),
                    subtitle: String::new(),
                    weight: 500,
                    wallpaper: false,
                },
            );
        }
        assert!(pool.update(captions.clone()));
        assert!(pool.update(captions.clone()));
        let entries = pool.read();
        for (index, caption) in &captions {
            assert!(caption == entries[*index].1.as_ref());
        }
        assert!(!pool.update(captions));
    }
}
