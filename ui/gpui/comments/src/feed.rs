use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use app_core::comments::{Comment, Pin, Vote};
use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, Context, Element, ElementId, Entity, FocusHandle,
    GlobalElementId, InspectorElementId, IntoElement, LayoutId, Pixels, Render, Style, StyleRefinement,
    TextStyle, WeakEntity, Window, canvas, div, point, prelude::*, px, relative, size,
};
use ui_core::snapshot::Load;
use ui_kit::ui::Palette;

use super::{CommentsPresentation, CommentsView, Id};

const HEIGHT_SCALE: f32 = 256.0;
const MAX_CACHED_ROW_HOSTS: usize = 128;

#[derive(Default)]
struct HeightTree {
    values: Vec<i64>,
    bit: Vec<i64>,
    total: i64,
}

impl HeightTree {
    fn to_fixed(height: Pixels) -> i64 {
        (f32::from(height).max(0.0) * HEIGHT_SCALE).round() as i64
    }

    fn from_fixed(units: i64) -> Pixels {
        px(units as f32 / HEIGHT_SCALE)
    }

    fn clear(&mut self) {
        self.values.clear();
        self.bit.clear();
        self.total = 0;
    }

    fn total_height(&self) -> Pixels {
        Self::from_fixed(self.total)
    }

    fn height(&self, index: usize) -> Pixels {
        self.values.get(index).copied().map_or(Pixels::ZERO, Self::from_fixed)
    }

    fn rebuild(&mut self, heights: impl IntoIterator<Item = Pixels>) {
        self.values.clear();
        self.total = 0;
        for height in heights {
            let fixed = Self::to_fixed(height);
            self.values.push(fixed);
            self.total += fixed;
        }
        let n = self.values.len();
        self.bit.clear();
        self.bit.resize(n + 1, 0);
        for (i, &value) in self.values.iter().enumerate() {
            let idx = i + 1;
            self.bit[idx] += value;
            let parent = idx + idx.isolate_lowest_one();
            if parent <= n {
                self.bit[parent] += self.bit[idx];
            }
        }
    }

    fn push(&mut self, height: Pixels) {
        let fixed = Self::to_fixed(height);
        if self.bit.is_empty() {
            self.bit.push(0);
        }
        self.values.push(fixed);
        self.total += fixed;
        let idx = self.values.len();
        let lowbit = idx.isolate_lowest_one();
        let stop = idx - lowbit;
        let mut sum = fixed;
        let mut j = idx - 1;
        while j > stop {
            sum += self.bit[j];
            j -= j.isolate_lowest_one();
        }
        self.bit.push(sum);
    }

    fn set(&mut self, index: usize, height: Pixels) -> Pixels {
        let next = Self::to_fixed(height);
        let Some(slot) = self.values.get_mut(index) else {
            return Pixels::ZERO;
        };
        let delta = next - *slot;
        if delta == 0 {
            return Pixels::ZERO;
        }
        *slot = next;
        self.total += delta;
        let mut i = index + 1;
        while i < self.bit.len() {
            self.bit[i] += delta;
            i += i.isolate_lowest_one();
        }
        Self::from_fixed(delta)
    }

    fn prefix_sum(&self, index: usize) -> Pixels {
        let mut i = index.min(self.values.len());
        let mut sum = 0i64;
        while i > 0 {
            sum += self.bit[i];
            i -= i.isolate_lowest_one();
        }
        Self::from_fixed(sum)
    }

    fn find_y(&self, y: Pixels) -> usize {
        let n = self.values.len();
        if n == 0 {
            return 0;
        }
        let target = Self::to_fixed(y);
        if target <= 0 {
            return 0;
        }
        if target >= self.total {
            return n;
        }
        let mut idx = 0usize;
        let mut acc = 0i64;
        let mut step = 1usize << (usize::BITS - 1 - n.leading_zeros());
        while step > 0 {
            let next = idx + step;
            if next <= n && acc + self.bit[next] <= target {
                idx = next;
                acc += self.bit[next];
            }
            step >>= 1;
        }
        idx
    }
}

#[derive(Clone, Copy)]
pub(super) struct FeedEntry {
    pub(super) source: RowSource,
    pub(super) id: Id,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SyncKey {
    sent_active: bool,
    source_len: usize,
    source_ptr: usize,
    first_id: Option<Id>,
    last_id: Option<Id>,
    selected: Option<Id>,
    thread_root: Option<Id>,
    thread_has_root: bool,
}

#[derive(Clone, PartialEq)]
struct LayoutKey {
    width: Pixels,
    content_width: Pixels,
    rem_size: Pixels,
    text_style: TextStyle,
    fold_lines: u16,
    presentation: CommentsPresentation,
    show_ip_location: bool,
    show_vip: bool,
    show_level: bool,
    show_author_liked: bool,
}

#[derive(Clone, PartialEq)]
struct RowSignature {
    layout_epoch: u64,
    data_version: u64,
    palette: Palette,
    busy: bool,
    work_busy: bool,
    uid: Option<Id>,
    owner_uid: Option<Id>,
    separated: bool,
    expanded: bool,
    selected: bool,
    keyboard_focused: bool,
    has_replies: bool,
    reply_count: u64,
    likes: u64,
    vote: Vote,
    pinned: Option<Pin>,
    author_liked: bool,
    author_replied: bool,
    folded: bool,
    thread_opener: bool,
    shortcuts_version: u64,
    notice: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
struct HostFrameKey {
    bounds: Bounds<Pixels>,
    clip: Bounds<Pixels>,
    rem_size: Pixels,
    scale_bits: u32,
}

struct RowSlot {
    owner: WeakEntity<CommentsView>,
    id: Id,
    source: RowSource,
    separated: bool,
    pending: Option<AnyElement>,
    measured: Option<Pixels>,
    rendered: bool,
    accessed_owner: bool,
}

struct RowHost {
    slot: Rc<RefCell<RowSlot>>,
}

impl Render for RowHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let slot = self.slot.clone();
        canvas(
            move |bounds, window, cx| {
                let pending = {
                    let mut state = slot.borrow_mut();
                    state.rendered = true;
                    state.pending.take()
                };
                let mut element = match pending {
                    Some(element) => {
                        slot.borrow_mut().accessed_owner = false;
                        element
                    }
                    None => {
                        let (owner, source, id, separated) = {
                            let mut state = slot.borrow_mut();
                            state.accessed_owner = true;
                            (state.owner.clone(), state.source, state.id, state.separated)
                        };
                        owner
                            .update(cx, |view, cx| {
                                let Some(row) = source.get(view).filter(|row| row.id == id) else {
                                    return div().into_any_element();
                                };
                                view.feed_row(row, separated, window, cx)
                            })
                            .unwrap_or_else(|_| div().into_any_element())
                    }
                };
                let measured = element.layout_as_root(
                    size(AvailableSpace::Definite(bounds.size.width), AvailableSpace::MaxContent),
                    window,
                    cx,
                );
                slot.borrow_mut().measured = Some(measured.height);
                element.prepaint_at(bounds.origin, window, cx);
                element
            },
            |_, mut element, window, cx| element.paint(window, cx),
        )
        .size_full()
    }
}

struct RowCache {
    focus: FocusHandle,
    host: Option<(Entity<RowHost>, Rc<RefCell<RowSlot>>)>,
    last_sig: Option<RowSignature>,
    last_frame: Option<HostFrameKey>,
    version: u64,
}

#[derive(Default)]
struct FeedState {
    entries: Vec<FeedEntry>,
    index_by_id: HashMap<Id, usize>,
    visibility: Vec<(Id, bool)>,
    heights: HeightTree,
    measured_epoch: Vec<u64>,
    base_heights: HashMap<Id, (u64, Pixels)>,
    rows: HashMap<Id, RowCache>,
    mounted_focus: Vec<(Id, FocusHandle)>,
    active_live: Vec<Id>,
    last_inline_thread_root: Option<Id>,
    last_replying_to: Option<Id>,
    layout_epoch: u64,
    last_layout_key: Option<LayoutKey>,
    last_bounds: Option<Bounds<Pixels>>,
    sync_key: Option<SyncKey>,
    projected_page_len: Option<usize>,
    dirty_entries: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct ExceedsKey {
    layout_epoch: u64,
    data_version: u64,
    width: Pixels,
    rem_size: Pixels,
    limit: usize,
    text_len: usize,
}

pub(super) struct FeedLayout {
    state: Rc<RefCell<FeedState>>,
    exceeds_cache: RefCell<HashMap<Id, (ExceedsKey, bool)>>,
    relayout_pending: Rc<Cell<bool>>,
}

impl Default for FeedLayout {
    fn default() -> Self {
        Self {
            state: Rc::new(RefCell::new(FeedState { layout_epoch: 1, ..FeedState::default() })),
            exceeds_cache: RefCell::default(),
            relayout_pending: Rc::default(),
        }
    }
}

impl FeedLayout {
    pub(super) fn reset(&mut self) {
        let mut state = self.state.borrow_mut();
        state.entries.clear();
        state.index_by_id.clear();
        state.visibility.clear();
        state.heights.clear();
        state.measured_epoch.clear();
        state.base_heights.clear();
        state.rows.clear();
        state.mounted_focus.clear();
        state.active_live.clear();
        state.last_inline_thread_root = None;
        state.last_replying_to = None;
        state.last_bounds = None;
        state.sync_key = None;
        state.projected_page_len = None;
        state.dirty_entries = true;
        state.layout_epoch = state.layout_epoch.wrapping_add(1).max(1);
        self.exceeds_cache.get_mut().clear();
    }

    pub(super) fn invalidate_filter(&mut self) {
        let mut state = self.state.borrow_mut();
        state.visibility.clear();
        state.projected_page_len = None;
        state.dirty_entries = true;
    }

    pub(super) fn invalidate_entries(&mut self) {
        let mut state = self.state.borrow_mut();
        state.projected_page_len = None;
        state.dirty_entries = true;
    }

    pub(super) fn mark_row_changed(&mut self, id: Id, cx: &mut App) {
        let host = {
            let mut state = self.state.borrow_mut();
            let mounted = state.mounted_focus.iter().any(|(mounted_id, _)| *mounted_id == id);
            let host = state.rows.get_mut(&id).and_then(|cache| {
                cache.version = cache.version.wrapping_add(1);
                cache.last_sig = None;
                cache.last_frame = None;
                if mounted {
                    cache.host.as_ref().map(|(entity, _)| entity.entity_id())
                } else {
                    cache.host = None;
                    None
                }
            });
            if let Some(&ix) = state.index_by_id.get(&id)
                && let Some(epoch) = state.measured_epoch.get_mut(ix)
            {
                *epoch = 0;
            }
            host
        };
        self.exceeds_cache.get_mut().remove(&id);
        if let Some(entity_id) = host {
            cx.notify(entity_id);
        }
    }

    pub(super) fn notify_mounted(&mut self, cx: &mut App) {
        let hosts: Vec<_> = {
            let mut state = self.state.borrow_mut();
            let mounted: Vec<_> = state.mounted_focus.iter().map(|(id, _)| *id).collect();
            let mut notify = Vec::with_capacity(mounted.len());
            for (id, cache) in &mut state.rows {
                cache.last_sig = None;
                cache.last_frame = None;
                if mounted.contains(id) {
                    if let Some((entity, _)) = &cache.host {
                        notify.push(entity.entity_id());
                    }
                } else {
                    cache.host = None;
                }
            }
            notify
        };
        for entity_id in hosts {
            cx.notify(entity_id);
        }
    }

    pub(super) fn len(&self) -> usize {
        self.state.borrow().entries.len()
    }

    pub(super) fn contains_id(&self, id: Id) -> bool {
        self.state.borrow().index_by_id.contains_key(&id)
    }

    pub(super) fn source_for_id(&self, id: Id) -> Option<RowSource> {
        let state = self.state.borrow();
        let &ix = state.index_by_id.get(&id)?;
        state.entries.get(ix).map(|entry| entry.source)
    }

    pub(super) fn entries_snapshot(&self) -> Vec<FeedEntry> {
        self.state.borrow().entries.clone()
    }

    pub(super) fn history_anchor(&self, viewport: Bounds<Pixels>) -> Option<(Id, f32)> {
        let state = self.state.borrow();
        let feed_bounds = state.last_bounds?;
        if !feed_bounds.intersects(&viewport) || state.entries.is_empty() {
            return None;
        }
        let vis_top = (viewport.top() - feed_bounds.top()).max(Pixels::ZERO);
        let ix = state.heights.find_y(vis_top);
        let entry = state.entries.get(ix)?;
        let row_top = feed_bounds.top() + state.heights.prefix_sum(ix);
        let row_height = state.heights.height(ix);
        let row_bounds = Bounds {
            origin: point(feed_bounds.left(), row_top),
            size: size(feed_bounds.size.width, row_height),
        };
        row_bounds
            .intersects(&viewport)
            .then(|| (entry.id, f32::from(row_top - viewport.top())))
    }

    pub(super) fn cached_exceeds_lines(
        &self,
        id: Id,
        width: Pixels,
        rem_size: Pixels,
        limit: usize,
        text_len: usize,
        compute: impl FnOnce() -> bool,
    ) -> bool {
        if limit == 0 {
            return false;
        }
        let (layout_epoch, data_version) = {
            let state = self.state.borrow();
            let version = state.rows.get(&id).map_or(0, |row| row.version);
            (state.layout_epoch, version)
        };
        let key = ExceedsKey {
            layout_epoch,
            data_version,
            width,
            rem_size,
            limit,
            text_len,
        };
        if let Some(&(cached_key, result)) = self.exceeds_cache.borrow().get(&id)
            && cached_key == key
        {
            return result;
        }
        let result = compute();
        let mut cache = self.exceeds_cache.borrow_mut();
        if cache.len() > 256 {
            cache.clear();
        }
        cache.insert(id, (key, result));
        result
    }
}

#[derive(Clone, Copy)]
pub(super) enum RowSource {
    Page(usize),
    Sent(usize),
    Thread,
}

impl RowSource {
    pub(super) fn get(self, view: &CommentsView) -> Option<&Comment> {
        match self {
            Self::Page(index) => view.page.page().and_then(|page| page.items.get(index)),
            Self::Sent(index) => view.sent.rows().get(index),
            Self::Thread => match &view.inline_thread()?.data {
                Load::Ready(data) => Some(&data.replies.root),
                Load::Loading | Load::Failed(_) => None,
            },
        }
    }
}

fn estimate_row_height(
    row: &Comment,
    width: Pixels,
    rem_size: Pixels,
    in_sidebar: bool,
    fold_lines: u16,
    has_replies: bool,
    separated: bool,
) -> Pixels {
    let scale = (f32::from(rem_size) / 16.0).max(0.5);
    let chrome = if in_sidebar { 72.0 } else { 84.0 };
    let line_height = if in_sidebar { 20.0 } else { 22.0 };
    let text_width = (f32::from(width) - if in_sidebar { 38.0 } else { 44.0 }).clamp(120.0, 720.0);
    let char_width = (if in_sidebar { 13.0 } else { 15.0 }) * scale;
    let chars_per_line = (text_width / char_width).max(8.0);
    let mut lines = 0usize;
    if row.folded {
        lines = 1;
    } else {
        for segment in row.message.split('\n') {
            let count = segment.chars().count();
            lines += ((count as f32 / chars_per_line).ceil() as usize).max(1);
        }
    }
    if fold_lines > 0 {
        lines = lines.min(usize::from(fold_lines));
    }
    let mut height = chrome + lines as f32 * line_height;
    if !row.pictures.is_empty() && !row.folded {
        height += 112.0;
    }
    if has_replies {
        let preview_limit = if in_sidebar { 1 } else { 2 };
        let preview_count = row.previews.len().min(preview_limit);
        if preview_count > 0 {
            height += 44.0 + preview_count as f32 * 24.0;
        } else {
            height += 32.0;
        }
    }
    if separated {
        height += 1.0;
    }
    px((height * scale).round())
}

struct FeedSyncInput<'a> {
    sent_active: bool,
    sent_rows: &'a [Comment],
    page_rows: &'a [Comment],
    thread_root_row: Option<&'a Comment>,
    selected: Option<Id>,
    thread_root: Option<Id>,
    width: Pixels,
    rem_size: Pixels,
    in_sidebar: bool,
    fold_lines: u16,
}

impl FeedSyncInput<'_> {
    fn sync_key(&self) -> SyncKey {
        let slice = if self.sent_active {
            self.sent_rows
        } else {
            self.page_rows
        };
        SyncKey {
            sent_active: self.sent_active,
            source_len: slice.len(),
            source_ptr: slice.as_ptr() as usize,
            first_id: slice.first().map(|row| row.id),
            last_id: slice.last().map(|row| row.id),
            selected: self.selected,
            thread_root: self.thread_root,
            thread_has_root: self.thread_root_row.is_some(),
        }
    }

    fn resolve(&self, source: RowSource) -> Option<&Comment> {
        match source {
            RowSource::Page(index) => self.page_rows.get(index),
            RowSource::Sent(index) => self.sent_rows.get(index),
            RowSource::Thread => self.thread_root_row,
        }
    }
}

impl FeedState {
    fn reset_collapsed_live(
        &mut self,
        inline_thread_root: Option<Id>,
        replying_to: Option<Id>,
        selected: Option<Id>,
        current_epoch: u64,
        estimate: impl Fn(usize, FeedEntry, usize) -> Pixels,
    ) -> bool {
        let is_live =
            |id: Id| inline_thread_root == Some(id) || replying_to == Some(id) || selected == Some(id);
        let mut reset_ids = Vec::new();
        let prev_live = std::mem::take(&mut self.active_live);
        for old_id in prev_live {
            if !is_live(old_id) && !reset_ids.contains(&old_id) {
                reset_ids.push(old_id);
            }
        }
        if let Some(old_root) = self.last_inline_thread_root
            && inline_thread_root != Some(old_root)
            && !reset_ids.contains(&old_root)
        {
            reset_ids.push(old_root);
        }
        if let Some(old_reply) = self.last_replying_to
            && replying_to != Some(old_reply)
            && !reset_ids.contains(&old_reply)
        {
            reset_ids.push(old_reply);
        }
        self.last_inline_thread_root = inline_thread_root;
        self.last_replying_to = replying_to;

        let count = self.entries.len();
        let mut changed = false;
        for old_id in reset_ids {
            if let Some(&ix) = self.index_by_id.get(&old_id) {
                if let Some(slot) = self.measured_epoch.get_mut(ix) {
                    *slot = 0;
                }
                let fallback = self
                    .base_heights
                    .get(&old_id)
                    .filter(|&&(epoch, _)| epoch == current_epoch)
                    .map(|&(_, base_h)| base_h)
                    .unwrap_or_else(|| estimate(ix, self.entries[ix], count));
                if self.heights.set(ix, fallback) != Pixels::ZERO {
                    changed = true;
                }
            }
        }
        for id in [inline_thread_root, replying_to, selected].into_iter().flatten() {
            if !self.active_live.contains(&id) {
                self.active_live.push(id);
            }
        }
        changed
    }
}

impl FeedLayout {
    fn sync(
        &self,
        input: FeedSyncInput<'_>,
        visible_fn: impl Fn(&Comment) -> bool,
        can_open_replies: impl Fn(&Comment) -> bool,
    ) {
        let key = input.sync_key();
        let mut state = self.state.borrow_mut();
        if !state.dirty_entries && state.sync_key == Some(key) {
            return;
        }

        let can_append = !state.dirty_entries
            && !key.sent_active
            && state.sync_key.is_some_and(|prev| {
                !prev.sent_active
                    && prev.selected == key.selected
                    && prev.thread_root == key.thread_root
                    && prev.thread_has_root == key.thread_has_root
                    && prev.first_id == key.first_id
                    && key.source_len > prev.source_len
            })
            && state.projected_page_len.is_some_and(|start| start < key.source_len);

        if can_append && let Some(start) = state.projected_page_len {
            let rows = input.page_rows;
            let has_new_owner_pin = rows[start..].iter().any(|row| row.pin == Some(Pin::Owner));
            let duplicates_thread_root = key.thread_root.is_some_and(|root| {
                state
                    .index_by_id
                    .get(&root)
                    .and_then(|&ix| state.entries.get(ix))
                    .is_some_and(|entry| matches!(entry.source, RowSource::Thread))
                    && rows[start..].iter().any(|row| row.id == root)
            });
            if !has_new_owner_pin && !duplicates_thread_root {
                let root = key.thread_root;
                let previous_last = state.entries.last().map(|entry| entry.id);
                let mut added = false;
                for (offset, row) in rows[start..].iter().enumerate() {
                    let index = start + offset;
                    let visible = visible_fn(row);
                    if index < state.visibility.len() {
                        state.visibility[index] = (row.id, visible);
                    } else {
                        state.visibility.push((row.id, visible));
                    }
                    if visible || input.selected == Some(row.id) || root == Some(row.id) {
                        let ix = state.entries.len();
                        let id = row.id;
                        state.entries.push(FeedEntry { source: RowSource::Page(index), id });
                        state.index_by_id.insert(id, ix);
                        let est = estimate_row_height(
                            row,
                            input.width,
                            input.rem_size,
                            input.in_sidebar,
                            input.fold_lines,
                            can_open_replies(row),
                            false,
                        );
                        state.heights.push(est);
                        state.measured_epoch.push(0);
                        added = true;
                    }
                }
                if added && let Some(prev_id) = previous_last {
                    let mounted =
                        state.mounted_focus.iter().any(|(mounted_id, _)| *mounted_id == prev_id);
                    if let Some(cache) = state.rows.get_mut(&prev_id) {
                        cache.last_sig = None;
                        cache.last_frame = None;
                        if !mounted {
                            cache.host = None;
                        }
                    }
                }
                state.projected_page_len = Some(rows.len());
                state.sync_key = Some(key);
                state.dirty_entries = false;
                return;
            }
        }

        let mut entries = Vec::new();
        if key.sent_active {
            entries.reserve(input.sent_rows.len());
            for (index, row) in input.sent_rows.iter().enumerate() {
                entries.push(FeedEntry { source: RowSource::Sent(index), id: row.id });
            }
            state.projected_page_len = None;
        } else {
            let rows = input.page_rows;
            let root = key.thread_root;
            entries.reserve(rows.len() + usize::from(root.is_some()));
            if let Some(row) = input.thread_root_row
                && !rows.iter().any(|item| item.id == row.id)
            {
                entries.push(FeedEntry { source: RowSource::Thread, id: row.id });
            }
            state.visibility.truncate(rows.len());
            for (index, row) in rows.iter().enumerate() {
                let visible = match state.visibility.get_mut(index) {
                    Some((id, visible)) if *id == row.id => *visible,
                    entry => {
                        let visible = visible_fn(row);
                        if let Some(entry) = entry {
                            *entry = (row.id, visible);
                        } else {
                            state.visibility.push((row.id, visible));
                        }
                        visible
                    }
                };
                if visible || input.selected == Some(row.id) || root == Some(row.id) {
                    entries.push(FeedEntry { source: RowSource::Page(index), id: row.id });
                }
            }
            if let Some(index) = entries.iter().position(|entry| {
                input
                    .resolve(entry.source)
                    .is_some_and(|row| row.pin == Some(Pin::Owner))
            }) {
                entries[..=index].rotate_right(1);
            }
            state.projected_page_len = Some(rows.len());
        }

        let count = entries.len();
        let current_epoch = state.layout_epoch;
        let mut index_by_id = HashMap::with_capacity(count);
        let mut heights = Vec::with_capacity(count);
        let mut measured_epoch = Vec::with_capacity(count);
        for (ix, entry) in entries.iter().enumerate() {
            index_by_id.insert(entry.id, ix);
            if let Some(&(epoch, height)) = state.base_heights.get(&entry.id) {
                heights.push(height);
                measured_epoch.push(if epoch == current_epoch { epoch } else { 0 });
            } else {
                let est = input.resolve(entry.source).map_or(px(96.), |row| {
                    estimate_row_height(
                        row,
                        input.width,
                        input.rem_size,
                        input.in_sidebar,
                        input.fold_lines,
                        can_open_replies(row),
                        ix + 1 < count,
                    )
                });
                heights.push(est);
                measured_epoch.push(0);
            }
        }
        state.entries = entries;
        state.index_by_id = index_by_id;
        state.heights.rebuild(heights);
        state.measured_epoch = measured_epoch;
        state.sync_key = Some(key);
        state.dirty_entries = false;
    }
}

impl CommentsView {
    pub(super) fn sync_feed(&self, rem_size: Pixels) {
        self.feed_layout.sync(
            FeedSyncInput {
                sent_active: self.sent.active(),
                sent_rows: self.sent.rows(),
                page_rows: self.page.page().map_or(&[][..], |page| page.items.as_slice()),
                thread_root_row: RowSource::Thread.get(self),
                selected: self.selected,
                thread_root: self.inline_thread().map(|thread| thread.root),
                width: px(self.width.max(1.)),
                rem_size,
                in_sidebar: self.scroll.presentation == CommentsPresentation::PlayerSidebar,
                fold_lines: self.prefs.fold_lines,
            },
            |row| self.visible(row),
            |row| self.can_open_replies(row),
        );
    }

    pub(super) fn virtual_feed(&self, window: &Window, cx: &Context<Self>) -> VirtualFeed {
        let inline_thread = self.inline_thread();
        let thread_open_reveal = inline_thread
            .is_some_and(|thread| !matches!(thread.data, Load::Loading) && thread.open_reveal.is_some());
        let thread_reply_reveal = inline_thread.is_some_and(|thread| thread.reveal.get().is_some());
        let thread_opener_focused = self
            .thread_buttons
            .opener
            .filter(|_| self.thread_buttons.open.is_focused(window));
        VirtualFeed {
            owner: cx.weak_entity(),
            state: self.feed_layout.state.clone(),
            relayout_pending: self.feed_layout.relayout_pending.clone(),
            scroll_presentation: self.scroll.presentation,
            content_width: self.content_width(window),
            palette: self.palette,
            busy: self.work.is_some() || self.request_in_flight() || self.thread_request.is_some(),
            work_busy: self.work.is_some(),
            uid: self.uid(),
            owner_uid: self.content().and_then(|content| content.owner),
            shortcuts_version: self.shortcuts_version,
            fold_lines: self.prefs.fold_lines,
            show_ip_location: self.prefs.show_ip_location,
            show_vip: self.prefs.show_vip,
            show_level: self.prefs.show_level,
            show_author_liked: self.prefs.show_author_liked,
            inline_thread_root: inline_thread.map(|thread| thread.root),
            replying_to: self.composers.replying_id(),
            selected: self.selected,
            pending_reveal: self.pending_reveal,
            keyboard_reveal: self.keyboard_row_to_reveal(window),
            history_anchor: self.history_anchor,
            thread_opener: self.thread_buttons.opener,
            thread_opener_focused,
            thread_open_reveal,
            thread_reply_reveal,
        }
    }
}

pub(super) struct VirtualFeed {
    owner: WeakEntity<CommentsView>,
    state: Rc<RefCell<FeedState>>,
    relayout_pending: Rc<Cell<bool>>,
    scroll_presentation: CommentsPresentation,
    content_width: Pixels,
    palette: Palette,
    busy: bool,
    work_busy: bool,
    uid: Option<Id>,
    owner_uid: Option<Id>,
    shortcuts_version: u64,
    fold_lines: u16,
    show_ip_location: bool,
    show_vip: bool,
    show_level: bool,
    show_author_liked: bool,
    inline_thread_root: Option<Id>,
    replying_to: Option<Id>,
    selected: Option<Id>,
    pending_reveal: Option<Id>,
    keyboard_reveal: Option<Id>,
    history_anchor: Option<(Id, f32)>,
    thread_opener: Option<Id>,
    thread_opener_focused: Option<Id>,
    thread_open_reveal: bool,
    thread_reply_reveal: bool,
}

impl VirtualFeed {
    fn is_live(&self, id: Id) -> bool {
        self.inline_thread_root == Some(id) || self.replying_to == Some(id) || self.selected == Some(id)
    }

    fn is_reveal(&self, id: Id) -> bool {
        self.keyboard_reveal == Some(id) || self.pending_reveal == Some(id)
    }

    fn request_relayout(&self, window: &mut Window) {
        if !self.relayout_pending.replace(true) {
            let pending = self.relayout_pending.clone();
            let owner = self.owner.clone();
            window.on_next_frame(move |_, cx| {
                pending.set(false);
                let _ = owner.update(cx, |_, cx| cx.notify());
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn row_signature(
        &self,
        entry: FeedEntry,
        separated: bool,
        layout_epoch: u64,
        data_version: u64,
        window: &Window,
        cx: &App,
    ) -> Option<RowSignature> {
        let view = self.owner.upgrade()?;
        let view = view.read(cx);
        let row = entry.source.get(view).filter(|row| row.id == entry.id)?;
        let id = entry.id;
        Some(RowSignature {
            layout_epoch,
            data_version,
            palette: self.palette,
            busy: self.busy,
            work_busy: self.work_busy,
            uid: self.uid,
            owner_uid: self.owner_uid,
            separated,
            expanded: view.expanded.contains(&id),
            selected: self.selected == Some(id),
            keyboard_focused: view.keyboard_row_focused(id, window),
            has_replies: view.can_open_replies(row),
            reply_count: row.reply_count,
            likes: row.likes,
            vote: row.vote,
            pinned: row.pin,
            author_liked: row.author_liked,
            author_replied: row.author_replied,
            folded: row.folded,
            thread_opener: self.thread_opener == Some(id),
            shortcuts_version: self.shortcuts_version,
            notice: view
                .row_notice
                .as_ref()
                .filter(|(target, _)| *target == id)
                .map(|(_, text)| text.clone()),
        })
    }

    fn build_row_element(
        &self,
        entry: FeedEntry,
        separated: bool,
        window: &Window,
        cx: &mut App,
    ) -> AnyElement {
        self.owner
            .update(cx, |view, cx| {
                let Some(row) = entry.source.get(view).filter(|row| row.id == entry.id) else {
                    return div().into_any_element();
                };
                view.feed_row(row, separated, window, cx)
            })
            .unwrap_or_else(|_| div().into_any_element())
    }

    #[allow(clippy::too_many_arguments)]
    fn prepaint_row(
        &self,
        ix: usize,
        entry: FeedEntry,
        count: usize,
        origin_x: Pixels,
        row_top: Pixels,
        width: Pixels,
        old_height: Pixels,
        clip: Bounds<Pixels>,
        current_epoch: u64,
        was_mounted: bool,
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> (AnyElement, Pixels, bool) {
        let id = entry.id;
        let separated = ix + 1 < count;
        let is_live = self.is_live(id);
        let expanded_live = self.inline_thread_root == Some(id) || self.replying_to == Some(id);
        let direct = is_live || self.is_reveal(id);
        let row_bounds = Bounds {
            origin: point(origin_x, row_top),
            size: size(width, old_height),
        };

        if direct || window.is_a11y_active() {
            let mut element = self.build_row_element(entry, separated, window, cx);
            let measured = window.with_id(("comment-feed-row", id.get()), |window| {
                window.set_focus_handle(focus, cx);
                let measured = element.layout_as_root(
                    size(AvailableSpace::Definite(width), AvailableSpace::MaxContent),
                    window,
                    cx,
                );
                element.prepaint_at(row_bounds.origin, window, cx);
                measured
            });
            let changed = {
                let mut state = self.state.borrow_mut();
                let delta = state.heights.set(ix, measured.height);
                if let Some(slot_epoch) = state.measured_epoch.get_mut(ix) {
                    *slot_epoch = current_epoch;
                }
                if !expanded_live {
                    state.base_heights.insert(id, (current_epoch, measured.height));
                }
                if let Some(cache) = state.rows.get_mut(&id) {
                    cache.last_sig = None;
                    cache.last_frame = None;
                    cache.host = None;
                }
                delta != Pixels::ZERO
            };
            return (element, measured.height, changed);
        }

        let frame_key = HostFrameKey {
            bounds: row_bounds,
            clip,
            rem_size: window.rem_size(),
            scale_bits: window.scale_factor().to_bits(),
        };

        let (data_version, existing_host, cached_sig, cached_frame) = {
            let state = self.state.borrow();
            let cache = state.rows.get(&id);
            (
                cache.map_or(0, |row| row.version),
                cache.and_then(|row| row.host.clone()),
                cache.and_then(|row| row.last_sig.clone()),
                cache.and_then(|row| row.last_frame),
            )
        };

        let sig = self.row_signature(entry, separated, current_epoch, data_version, window, cx);
        let sig_changed = cached_sig.is_none() || cached_sig != sig;
        let frame_changed = cached_frame != Some(frame_key);

        let (host, slot) = match existing_host {
            Some(pair) => pair,
            None => {
                let slot = Rc::new(RefCell::new(RowSlot {
                    owner: self.owner.clone(),
                    id,
                    source: entry.source,
                    separated,
                    pending: None,
                    measured: None,
                    rendered: false,
                    accessed_owner: false,
                }));
                let host = cx.new(|_| RowHost { slot: slot.clone() });
                if let Some(cache) = self.state.borrow_mut().rows.get_mut(&id) {
                    cache.host = Some((host.clone(), slot.clone()));
                }
                (host, slot)
            }
        };

        let accessed_owner = {
            let mut slot_state = slot.borrow_mut();
            slot_state.source = entry.source;
            slot_state.separated = separated;
            slot_state.measured = None;
            slot_state.rendered = false;
            slot_state.pending = None;
            slot_state.accessed_owner
        };

        if sig_changed || frame_changed || accessed_owner || !was_mounted {
            let built = self.build_row_element(entry, separated, window, cx);
            slot.borrow_mut().pending = Some(built);
        }

        let mut element = host
            .clone()
            .cached(StyleRefinement::default().w(width).h(old_height))
            .into_any_element();
        window.with_id(("comment-feed-row", id.get()), |window| {
            window.set_focus_handle(focus, cx);
            element.prepaint_as_root(row_bounds.origin, row_bounds.size.into(), window, cx);
        });

        let (rendered, measured_height) = {
            let mut slot_state = slot.borrow_mut();
            slot_state.pending = None;
            (slot_state.rendered, slot_state.measured)
        };

        if sig_changed && !rendered {
            let entity_id = host.entity_id();
            cx.defer(move |cx| cx.notify(entity_id));
        }

        let (actual_height, changed) = if let Some(measured) = measured_height {
            let mut state = self.state.borrow_mut();
            let delta = state.heights.set(ix, measured);
            if let Some(slot_epoch) = state.measured_epoch.get_mut(ix) {
                *slot_epoch = current_epoch;
            }
            state.base_heights.insert(id, (current_epoch, measured));
            if let Some(cache) = state.rows.get_mut(&id) {
                cache.last_sig = sig;
                cache.last_frame = Some(frame_key);
            }
            (measured, delta != Pixels::ZERO)
        } else {
            if rendered && let Some(cache) = self.state.borrow_mut().rows.get_mut(&id) {
                cache.last_sig = sig;
                cache.last_frame = Some(frame_key);
            }
            (old_height, false)
        };

        (element, actual_height, changed)
    }
}

pub(super) struct VirtualFeedPrepaint {
    rows: Vec<(Id, AnyElement)>,
}

impl Element for VirtualFeed {
    type RequestLayoutState = ();
    type PrepaintState = VirtualFeedPrepaint;

    fn id(&self) -> Option<ElementId> {
        Some("comment-virtual-feed".into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = self.state.borrow().heights.total_height().into();
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let layout_key = LayoutKey {
            width: bounds.size.width,
            content_width: self.content_width,
            rem_size: window.rem_size(),
            text_style: window.text_style(),
            fold_lines: self.fold_lines,
            presentation: self.scroll_presentation,
            show_ip_location: self.show_ip_location,
            show_vip: self.show_vip,
            show_level: self.show_level,
            show_author_liked: self.show_author_liked,
        };

        let mut needs_relayout = false;
        let (count, current_epoch, history_target, prev_mounted_focus) = {
            let mut state = self.state.borrow_mut();
            state.last_bounds = Some(bounds);
            if state.last_layout_key.as_ref() != Some(&layout_key) {
                state.layout_epoch = state.layout_epoch.wrapping_add(1).max(1);
                state.last_layout_key = Some(layout_key);
                let mounted: Vec<_> = state.mounted_focus.iter().map(|(id, _)| *id).collect();
                for (id, cache) in &mut state.rows {
                    cache.last_sig = None;
                    cache.last_frame = None;
                    if !mounted.contains(id) {
                        cache.host = None;
                    }
                }
            }
            let current_epoch = state.layout_epoch;

            let in_sidebar = self.scroll_presentation == CommentsPresentation::PlayerSidebar;
            let row_width = bounds.size.width.max(px(1.));
            let rem_size = window.rem_size();
            let fold_lines = self.fold_lines;
            let owner = self.owner.upgrade();
            if state.reset_collapsed_live(
                self.inline_thread_root,
                self.replying_to,
                self.selected,
                current_epoch,
                |ix, entry, count| {
                    owner
                        .as_ref()
                        .and_then(|owner| {
                            let view = owner.read(cx);
                            let row = entry.source.get(view)?;
                            Some(estimate_row_height(
                                row,
                                row_width,
                                rem_size,
                                in_sidebar,
                                fold_lines,
                                view.can_open_replies(row),
                                ix + 1 < count,
                            ))
                        })
                        .unwrap_or(px(96.))
                },
            ) {
                needs_relayout = true;
            }

            let history_target = self.history_anchor.and_then(|(anchor_id, top)| {
                let &ix = state.index_by_id.get(&anchor_id)?;
                let current_top = bounds.top() + state.heights.prefix_sum(ix);
                Some((anchor_id, top, current_top))
            });

            let prev_mounted_focus = std::mem::take(&mut state.mounted_focus);
            (state.entries.len(), current_epoch, history_target, prev_mounted_focus)
        };

        if let Some((id, top, current_top)) = history_target {
            let owner = self.owner.clone();
            let presentation = self.scroll_presentation;
            window.on_next_frame(move |window, cx| {
                let _ = owner.update(cx, |view, cx| {
                    if view.scroll.presentation == presentation
                        && view.history_anchor.take_if(|(anchor, _)| *anchor == id).is_some()
                    {
                        let scroll = &view.scroll.active().target;
                        scroll.shift(px(top) - (current_top - scroll.bounds().top()));
                        window.refresh();
                        cx.notify();
                    }
                });
            });
        }

        if count == 0 {
            if needs_relayout {
                self.request_relayout(window);
            }
            return VirtualFeedPrepaint { rows: Vec::new() };
        }

        let clip = window.content_mask().bounds;
        let feed_visible = bounds.bottom() > clip.top() && bounds.top() < clip.bottom();
        let mut painted = Vec::new();
        let mut next_mounted_focus = Vec::new();
        let mut rendered_range = count..count;

        if feed_visible {
            let vis_top = (clip.top() - bounds.top()).max(Pixels::ZERO);
            let (vis_start, start_offset) = {
                let state = self.state.borrow();
                let start = state.heights.find_y(vis_top);
                (start, state.heights.prefix_sum(start))
            };
            let mut ix = vis_start;
            let mut y = bounds.top() + start_offset;
            rendered_range.start = vis_start;

            while ix < count && y < clip.bottom() {
                let (entry, old_height, focus) = {
                    let mut state = self.state.borrow_mut();
                    let entry = state.entries[ix];
                    let old_height = state.heights.height(ix);
                    let focus = state
                        .rows
                        .entry(entry.id)
                        .or_insert_with(|| RowCache {
                            focus: cx.focus_handle(),
                            host: None,
                            last_sig: None,
                            last_frame: None,
                            version: 0,
                        })
                        .focus
                        .clone();
                    (entry, old_height, focus)
                };
                next_mounted_focus.push((entry.id, focus.clone()));
                let was_mounted = prev_mounted_focus.iter().any(|(prev_id, _)| *prev_id == entry.id);
                let (element, actual_height, changed) = self.prepaint_row(
                    ix,
                    entry,
                    count,
                    bounds.left(),
                    y,
                    bounds.size.width,
                    old_height,
                    clip,
                    current_epoch,
                    was_mounted,
                    &focus,
                    window,
                    cx,
                );
                if changed {
                    needs_relayout = true;
                }
                painted.push((entry.id, element));
                y += actual_height;
                ix += 1;
            }
            rendered_range.end = ix;
        }

        let mut extra_ids: Vec<Id> = Vec::new();
        let mut push_extra = |id: Id| {
            if !extra_ids.contains(&id) {
                extra_ids.push(id);
            }
        };
        if let Some(id) = self.pending_reveal {
            push_extra(id);
        }
        if let Some(id) = self.keyboard_reveal {
            push_extra(id);
        }
        if let Some(id) = self.replying_to {
            push_extra(id);
        }
        if let Some(id) = self.thread_opener_focused {
            push_extra(id);
        }
        if let Some(root) = self.inline_thread_root
            && (self.thread_open_reveal
                || self.thread_reply_reveal
                || self.pending_reveal.is_some()
                || self.keyboard_reveal.is_some())
        {
            push_extra(root);
        }
        for (id, focus) in &prev_mounted_focus {
            if focus.contains_focused(window, cx) {
                push_extra(*id);
            }
        }

        for id in extra_ids {
            let item = {
                let mut state = self.state.borrow_mut();
                state.index_by_id.get(&id).copied().and_then(|ix| {
                    if rendered_range.contains(&ix) {
                        return None;
                    }
                    let entry = *state.entries.get(ix)?;
                    let row_top = bounds.top() + state.heights.prefix_sum(ix);
                    let old_height = state.heights.height(ix);
                    let focus = state
                        .rows
                        .entry(entry.id)
                        .or_insert_with(|| RowCache {
                            focus: cx.focus_handle(),
                            host: None,
                            last_sig: None,
                            last_frame: None,
                            version: 0,
                        })
                        .focus
                        .clone();
                    Some((ix, entry, row_top, old_height, focus))
                })
            };
            if let Some((ix, entry, row_top, old_height, focus)) = item {
                next_mounted_focus.push((entry.id, focus.clone()));
                let was_mounted = prev_mounted_focus.iter().any(|(prev_id, _)| *prev_id == entry.id);
                let (element, _, changed) = self.prepaint_row(
                    ix,
                    entry,
                    count,
                    bounds.left(),
                    row_top,
                    bounds.size.width,
                    old_height,
                    clip,
                    current_epoch,
                    was_mounted,
                    &focus,
                    window,
                    cx,
                );
                if changed {
                    needs_relayout = true;
                }
                painted.push((entry.id, element));
            }
        }

        {
            let mut state = self.state.borrow_mut();
            state.mounted_focus = next_mounted_focus;
            if state.rows.len() > MAX_CACHED_ROW_HOSTS {
                let mounted = state.mounted_focus.iter().map(|(id, _)| *id).collect::<Vec<_>>();
                let live = state.active_live.clone();
                state.rows.retain(|id, _| mounted.contains(id) || live.contains(id));
            }
        }

        if needs_relayout {
            self.request_relayout(window);
        }

        VirtualFeedPrepaint { rows: painted }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        state: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        for (id, row) in &mut state.rows {
            window.with_id(("comment-feed-row", id.get()), |window| {
                row.paint(window, cx);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, TestDispatcher, component::Root};

    #[cfg(debug_assertions)]
    const ACTIONS: [&str; 5] = [
        "toggle-comment-thread",
        "comment-like",
        "comment-dislike",
        "reply-to-comment",
        "expand-comment",
    ];

    #[cfg(debug_assertions)]
    fn controls(clicks: Rc<RefCell<Vec<&'static str>>>) -> AnyElement {
        use gpui_kit::{
            assets::IconName,
            base::Button,
            component::menu::{DropdownMenu, PopupMenuItem},
        };
        use ui_kit::ui;

        let buttons = ACTIONS.map(|id| {
            let clicks = clicks.clone();
            Button::new(id)
                .size(px(32.))
                .debug_selector(move || id.into())
                .on_click(move |_, _, _| clicks.borrow_mut().push(id))
        });
        let menu = ui::page::icon_button("comment-menu", IconName::Ellipsis, "更多")
            .debug_selector(|| "comment-menu".into())
            .dropdown_menu_with_anchor(gpui_kit::Anchor::TopCenter, |menu, _, _| {
                menu.item(PopupMenuItem::new("复制"))
            })
            .on_open_change(move |open, _, _| {
                if *open {
                    clicks.borrow_mut().push("comment-menu");
                }
            });
        div().flex().children(buttons).child(menu).into_any_element()
    }

    #[cfg(debug_assertions)]
    #[test]
    fn cached_row_buttons_keep_the_press_across_focus_redraws() {
        use gpui_kit::{Modifiers, MouseButton};

        struct Host(Rc<RefCell<Option<AnyElement>>>);
        impl Render for Host {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let pending = self.0.clone();
                canvas(
                    move |bounds, window, cx| {
                        let mut el =
                            pending.borrow_mut().take().unwrap_or_else(|| div().into_any_element());
                        el.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
                        el
                    },
                    |_, mut el, window, cx| el.paint(window, cx),
                )
                .size_full()
            }
        }

        struct Row {
            focus: FocusHandle,
            host: Entity<Host>,
            pending: Rc<RefCell<Option<AnyElement>>>,
            clicks: Rc<RefCell<Vec<&'static str>>>,
        }

        impl Render for Row {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let focus = self.focus.clone();
                let host = self.host.clone();
                let pending = self.pending.clone();
                let clicks = self.clicks.clone();
                canvas(
                    move |bounds, window, cx| {
                        *pending.borrow_mut() = Some(controls(clicks));
                        let mut el = host
                            .cached(
                                StyleRefinement::default().w(bounds.size.width).h(bounds.size.height),
                            )
                            .into_any_element();
                        window.with_id(("comment-feed-row", 1usize), |window| {
                            window.set_focus_handle(&focus, cx);
                            el.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
                        });
                        el
                    },
                    |_, mut row, window, cx| {
                        window.with_id(("comment-feed-row", 1usize), |window| {
                            row.paint(window, cx);
                        });
                    },
                )
                .w(px(240.))
                .h(px(32.))
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let clicks = Rc::new(RefCell::new(Vec::new()));
        let row = app.update(|cx| {
            let pending = Rc::new(RefCell::new(None));
            let host = cx.new(|_| Host(pending.clone()));
            cx.new(|cx| Row {
                focus: cx.focus_handle(),
                host,
                pending,
                clicks: clicks.clone(),
            })
        });
        let (_, cx) = app.add_window_view(|window, cx| Root::new(row.clone(), window, cx));
        cx.run_until_parked();
        let position = cx.debug_bounds(ACTIONS[0]).unwrap().center();
        cx.simulate_mouse_down(position, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        let other = cx.debug_bounds(ACTIONS[1]).unwrap().center();
        cx.simulate_mouse_up(other, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        assert!(clicks.borrow().is_empty());

        for id in ACTIONS.into_iter().chain([ACTIONS[0]]) {
            let position = cx.debug_bounds(id).unwrap().center();
            cx.simulate_mouse_down(position, MouseButton::Left, Modifiers::default());
            cx.run_until_parked();
            assert!(clicks.borrow().is_empty());
            cx.simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
            cx.run_until_parked();
            assert_eq!(*clicks.borrow(), [id]);
            clicks.borrow_mut().clear();
        }

        let menu = cx.debug_bounds("comment-menu").unwrap().center();
        cx.simulate_click(menu, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(*clicks.borrow(), ["comment-menu"]);
    }

    #[test]
    fn row_host_reuses_prepaint_across_parent_notifies_and_rebuilds_on_width_or_row_notify() {
        struct CountingHost {
            renders: Rc<Cell<usize>>,
        }
        impl Render for CountingHost {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                self.renders.set(self.renders.get() + 1);
                div().size_full()
            }
        }
        struct Parent {
            host: Entity<CountingHost>,
            width: Pixels,
        }
        impl Render for Parent {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let host = self.host.clone();
                let width = self.width;
                canvas(
                    move |bounds, window, cx| {
                        let mut el = host
                            .cached(StyleRefinement::default().w(width).h(px(64.)))
                            .into_any_element();
                        el.prepaint_as_root(bounds.origin, size(width, px(64.)).into(), window, cx);
                        el
                    },
                    |_, mut el, window, cx| el.paint(window, cx),
                )
                .w(width)
                .h(px(64.))
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let renders = Rc::new(Cell::new(0));
        let host = app.update(|cx| cx.new(|_| CountingHost { renders: renders.clone() }));
        let parent = app.update(|cx| cx.new(|_| Parent { host: host.clone(), width: px(400.) }));
        let (_, cx) = app.add_window_view(|window, cx| Root::new(parent.clone(), window, cx));
        cx.run_until_parked();
        let initial = renders.get();
        assert!(initial >= 1);

        for _ in 0..5 {
            cx.update(|_, cx| parent.update(cx, |_, cx| cx.notify()));
            cx.run_until_parked();
        }
        assert_eq!(renders.get(), initial);

        cx.update(|_, cx| {
            parent.update(cx, |view, cx| {
                view.width = px(401.);
                cx.notify();
            });
        });
        cx.run_until_parked();
        assert_eq!(renders.get(), initial + 1);

        cx.update(|_, cx| host.update(cx, |_, cx| cx.notify()));
        cx.run_until_parked();
        assert_eq!(renders.get(), initial + 2);
    }

    #[test]
    fn height_tree_maintains_exact_prefix_sums_across_updates_and_appends() {
        let mut tree = HeightTree::default();
        tree.rebuild([px(80.5), px(120.25), px(64.0), px(200.75)]);
        assert_eq!(tree.total_height(), px(465.5));
        assert_eq!(tree.prefix_sum(0), px(0.));
        assert_eq!(tree.prefix_sum(1), px(80.5));
        assert_eq!(tree.prefix_sum(2), px(200.75));
        assert_eq!(tree.prefix_sum(3), px(264.75));
        assert_eq!(tree.prefix_sum(4), px(465.5));

        assert_eq!(tree.find_y(px(0.)), 0);
        assert_eq!(tree.find_y(px(80.4)), 0);
        assert_eq!(tree.find_y(px(80.5)), 1);
        assert_eq!(tree.find_y(px(264.75)), 3);
        assert_eq!(tree.find_y(px(465.5)), 4);

        let delta = tree.set(1, px(150.25));
        assert_eq!(delta, px(30.0));
        assert_eq!(tree.total_height(), px(495.5));
        assert_eq!(tree.prefix_sum(2), px(230.75));
        assert_eq!(tree.find_y(px(230.75)), 2);

        tree.push(px(90.0));
        tree.push(px(110.5));
        assert_eq!(tree.total_height(), px(696.0));
        assert_eq!(tree.prefix_sum(5), px(585.5));
        assert_eq!(tree.find_y(px(585.5)), 5);
    }

    #[test]
    fn feed_layout_resolves_history_anchor_and_invalidates_individual_rows() {
        let app = TestAppContext::build(TestDispatcher::new(0), None);
        let mut layout = FeedLayout::default();
        let ids: Vec<Id> = (1..=500).map(|n| Id::new(n).unwrap()).collect();
        {
            let mut state = layout.state.borrow_mut();
            state.entries = ids
                .iter()
                .enumerate()
                .map(|(ix, &id)| FeedEntry { source: RowSource::Page(ix), id })
                .collect();
            state.index_by_id = ids.iter().enumerate().map(|(ix, &id)| (id, ix)).collect();
            state.heights.rebuild(vec![px(100.); ids.len()]);
            state.measured_epoch = vec![1; ids.len()];
            state.last_bounds = Some(Bounds {
                origin: point(px(0.), px(-25_030.)),
                size: size(px(720.), px(50_000.)),
            });
        }
        let viewport = Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(720.), px(800.)),
        };
        assert_eq!(layout.history_anchor(viewport), Some((ids[250], -30.)));

        let calls = Cell::new(0usize);
        let first = layout.cached_exceeds_lines(ids[10], px(640.), px(16.), 6, 40, || {
            calls.set(calls.get() + 1);
            false
        });
        let second = layout.cached_exceeds_lines(ids[10], px(640.), px(16.), 6, 40, || {
            calls.set(calls.get() + 1);
            true
        });
        assert!(!first && !second);
        assert_eq!(calls.get(), 1);

        app.update(|cx| layout.mark_row_changed(ids[10], cx));
        assert_eq!(layout.state.borrow().measured_epoch[10], 0);
        assert_eq!(layout.state.borrow().measured_epoch[11], 1);
        let third = layout.cached_exceeds_lines(ids[10], px(640.), px(16.), 6, 40, || {
            calls.set(calls.get() + 1);
            true
        });
        assert!(third);
        assert_eq!(calls.get(), 2);
    }

    fn test_comment(n: u64, pin: Option<Pin>) -> Comment {
        Comment {
            id: Id::new(n).unwrap(),
            root: None,
            parent: None,
            author: Default::default(),
            message: format!("comment body #{n}"),
            posted_at: 1_700_000_000,
            ip_location: None,
            likes: 0,
            vote: Vote::None,
            reply_count: 0,
            previews: Vec::new(),
            pictures: Vec::new(),
            emotes: Default::default(),
            mentions: Default::default(),
            links: Default::default(),
            folded: false,
            pin,
            author_liked: false,
            author_replied: false,
            commercial: false,
        }
    }

    fn sample_signature(shortcuts_version: u64) -> RowSignature {
        RowSignature {
            layout_epoch: 1,
            data_version: 0,
            palette: Palette::LIGHT,
            busy: false,
            work_busy: false,
            uid: None,
            owner_uid: None,
            separated: true,
            expanded: false,
            selected: false,
            keyboard_focused: false,
            has_replies: false,
            reply_count: 0,
            likes: 0,
            vote: Vote::None,
            pinned: None,
            author_liked: false,
            author_replied: false,
            folded: false,
            thread_opener: false,
            shortcuts_version,
            notice: None,
        }
    }

    #[test]
    fn notify_mounted_and_mark_row_changed_invalidate_mounted_and_drop_offscreen_hosts() {
        struct Parent {
            host: Entity<RowHost>,
            slot: Rc<RefCell<RowSlot>>,
            renders: Rc<Cell<usize>>,
        }
        impl Render for Parent {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let host = self.host.clone();
                let slot = self.slot.clone();
                let renders = self.renders.clone();
                canvas(
                    move |bounds, window, cx| {
                        let renders = renders.clone();
                        slot.borrow_mut().pending = Some(
                            canvas(
                                move |_, _, _| {
                                    renders.set(renders.get() + 1);
                                },
                                |_, _, _, _| {},
                            )
                            .size_full()
                            .into_any_element(),
                        );
                        let mut el = host
                            .cached(StyleRefinement::default().w(px(320.)).h(px(64.)))
                            .into_any_element();
                        el.prepaint_as_root(bounds.origin, size(px(320.), px(64.)).into(), window, cx);
                        el
                    },
                    |_, mut el, window, cx| el.paint(window, cx),
                )
                .w(px(320.))
                .h(px(64.))
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let mounted_id = Id::new(1).unwrap();
        let offscreen_id = Id::new(2).unwrap();
        let pinned_offscreen_id = Id::new(3).unwrap();
        let renders = Rc::new(Cell::new(0));
        let mut layout = FeedLayout::default();

        let (parent, mounted_entity_id) = app.update(|cx| {
            let make_host = |id: Id, cx: &mut App| {
                let slot = Rc::new(RefCell::new(RowSlot {
                    owner: WeakEntity::new_invalid(),
                    id,
                    source: RowSource::Page(0),
                    separated: true,
                    pending: None,
                    measured: None,
                    rendered: false,
                    accessed_owner: false,
                }));
                let host = cx.new(|_| RowHost { slot: slot.clone() });
                (host, slot)
            };
            let (mounted_host, mounted_slot) = make_host(mounted_id, cx);
            let mounted_entity_id = mounted_host.entity_id();
            let (offscreen_host, offscreen_slot) = make_host(offscreen_id, cx);
            let (pinned_host, pinned_slot) = make_host(pinned_offscreen_id, cx);
            let frame = HostFrameKey {
                bounds: Bounds {
                    origin: point(px(0.), px(0.)),
                    size: size(px(320.), px(64.)),
                },
                clip: Bounds {
                    origin: point(px(0.), px(0.)),
                    size: size(px(320.), px(400.)),
                },
                rem_size: px(16.),
                scale_bits: 1.0f32.to_bits(),
            };
            let mounted_focus = cx.focus_handle();
            {
                let mut state = layout.state.borrow_mut();
                state.mounted_focus.push((mounted_id, mounted_focus.clone()));
                state.rows.insert(
                    mounted_id,
                    RowCache {
                        focus: mounted_focus,
                        host: Some((mounted_host.clone(), mounted_slot.clone())),
                        last_sig: Some(sample_signature(1)),
                        last_frame: Some(frame),
                        version: 0,
                    },
                );
                state.rows.insert(
                    offscreen_id,
                    RowCache {
                        focus: cx.focus_handle(),
                        host: Some((offscreen_host, offscreen_slot)),
                        last_sig: Some(sample_signature(1)),
                        last_frame: Some(frame),
                        version: 0,
                    },
                );
                state.rows.insert(
                    pinned_offscreen_id,
                    RowCache {
                        focus: cx.focus_handle(),
                        host: Some((pinned_host, pinned_slot)),
                        last_sig: Some(sample_signature(1)),
                        last_frame: Some(frame),
                        version: 0,
                    },
                );
            }
            let parent = cx.new(|_| Parent {
                host: mounted_host,
                slot: mounted_slot,
                renders: renders.clone(),
            });
            (parent, mounted_entity_id)
        });

        let (_, cx) = app.add_window_view(|window, cx| Root::new(parent.clone(), window, cx));
        cx.run_until_parked();
        let initial = renders.get();
        assert!(initial >= 1);

        cx.update(|_, cx| layout.mark_row_changed(pinned_offscreen_id, cx));
        {
            let state = layout.state.borrow();
            let pinned = state.rows.get(&pinned_offscreen_id).unwrap();
            assert!(pinned.host.is_none());
            assert!(pinned.last_sig.is_none());
            assert!(pinned.last_frame.is_none());
            assert_eq!(pinned.version, 1);
            assert!(state.rows.get(&offscreen_id).unwrap().host.is_some());
        }

        cx.update(|_, cx| layout.notify_mounted(cx));
        cx.run_until_parked();
        assert_eq!(renders.get(), initial + 1);
        {
            let state = layout.state.borrow();
            let mounted = state.rows.get(&mounted_id).unwrap();
            assert_eq!(
                mounted.host.as_ref().map(|(entity, _)| entity.entity_id()),
                Some(mounted_entity_id)
            );
            assert!(mounted.last_sig.is_none());
            assert!(mounted.last_frame.is_none());

            let offscreen = state.rows.get(&offscreen_id).unwrap();
            assert!(offscreen.host.is_none());
            assert!(offscreen.last_sig.is_none());
            assert!(offscreen.last_frame.is_none());
        }
        assert!(sample_signature(1) != sample_signature(2));
    }

    #[test]
    fn sync_feed_append_rebuilds_when_open_thread_root_arrives_in_later_page() {
        let root_id = Id::new(99).unwrap();
        let thread_root_row = test_comment(99, None);

        for with_owner_pin in [false, true] {
            let layout = FeedLayout::default();
            let mut page_rows = if with_owner_pin {
                vec![test_comment(1, Some(Pin::Owner)), test_comment(2, None)]
            } else {
                vec![test_comment(1, None), test_comment(2, None)]
            };

            layout.sync(
                FeedSyncInput {
                    sent_active: false,
                    sent_rows: &[],
                    page_rows: &page_rows,
                    thread_root_row: Some(&thread_root_row),
                    selected: None,
                    thread_root: Some(root_id),
                    width: px(720.),
                    rem_size: px(16.),
                    in_sidebar: false,
                    fold_lines: 6,
                },
                |_| true,
                |_| false,
            );
            {
                let state = layout.state.borrow();
                assert_eq!(state.entries.len(), 3);
                let expected_ix = usize::from(with_owner_pin);
                assert_eq!(state.entries[expected_ix].id, root_id);
                assert!(matches!(state.entries[expected_ix].source, RowSource::Thread));
                assert_eq!(state.index_by_id.get(&root_id), Some(&expected_ix));
            }

            page_rows.push(test_comment(3, None));
            page_rows.push(test_comment(99, None));
            layout.sync(
                FeedSyncInput {
                    sent_active: false,
                    sent_rows: &[],
                    page_rows: &page_rows,
                    thread_root_row: Some(&thread_root_row),
                    selected: None,
                    thread_root: Some(root_id),
                    width: px(720.),
                    rem_size: px(16.),
                    in_sidebar: false,
                    fold_lines: 6,
                },
                |_| true,
                |_| false,
            );
            let state = layout.state.borrow();
            let matches: Vec<_> = state
                .entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.id == root_id)
                .collect();
            assert_eq!(matches.len(), 1, "with_owner_pin={with_owner_pin}");
            assert!(matches!(matches[0].1.source, RowSource::Page(3)));
            assert_eq!(state.index_by_id.get(&root_id), Some(&matches[0].0));
            assert_eq!(state.entries.len(), 4);
            if with_owner_pin {
                assert_eq!(state.entries[0].id, Id::new(1).unwrap());
            }
        }
    }

    #[test]
    fn offscreen_collapse_restores_estimated_height_without_base_height_even_when_selected() {
        let row_a = test_comment(1, None);
        let row_b = test_comment(2, None);
        let id_a = row_a.id;
        let id_b = row_b.id;
        let estimated = estimate_row_height(&row_a, px(720.), px(16.), false, 6, false, true);

        let mut state = FeedState {
            layout_epoch: 1,
            entries: vec![
                FeedEntry { source: RowSource::Page(0), id: id_a },
                FeedEntry { source: RowSource::Page(1), id: id_b },
            ],
            index_by_id: HashMap::from([(id_a, 0), (id_b, 1)]),
            measured_epoch: vec![1, 1],
            ..FeedState::default()
        };
        state.heights.rebuild([px(920.), px(100.)]);
        state.active_live = vec![id_a];
        state.last_inline_thread_root = Some(id_a);

        let changed = state.reset_collapsed_live(None, None, Some(id_a), 1, |_, _, _| estimated);
        assert!(changed);
        assert_eq!(state.heights.height(0), estimated);
        assert_eq!(state.measured_epoch[0], 0);
        assert_eq!(state.active_live, [id_a]);

        state.heights.set(0, px(880.));
        state.measured_epoch[0] = 1;
        state.base_heights.insert(id_a, (1, px(132.)));
        let changed = state.reset_collapsed_live(None, None, None, 1, |_, _, _| estimated);
        assert!(changed);
        assert_eq!(state.heights.height(0), px(132.));

        state.active_live = vec![id_a];
        state.last_inline_thread_root = Some(id_a);
        state.heights.set(0, px(880.));
        let changed = state.reset_collapsed_live(None, None, None, 2, |_, _, _| px(160.));
        assert!(changed);
        assert_eq!(state.heights.height(0), px(160.));
    }

    #[test]
    fn deferred_sig_invalidation_during_prepaint_redraws_cached_row_host() {
        use gpui_kit::{Context, TestAppContext, TestDispatcher, component::Root};

        struct FeedParent {
            id: Id,
            state: Rc<RefCell<FeedState>>,
            relayout_pending: Rc<Cell<bool>>,
            shortcuts_version: u64,
        }
        impl Render for FeedParent {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .w(px(320.))
                    .h(px(200.))
                    .overflow_hidden()
                    .child(div().mt(px(250.)).w_full().child(VirtualFeed {
                        owner: WeakEntity::new_invalid(),
                        state: self.state.clone(),
                        relayout_pending: self.relayout_pending.clone(),
                        scroll_presentation: CommentsPresentation::Page,
                        content_width: px(320.),
                        palette: Palette::LIGHT,
                        busy: false,
                        work_busy: false,
                        uid: None,
                        owner_uid: None,
                        shortcuts_version: self.shortcuts_version,
                        fold_lines: 6,
                        show_ip_location: false,
                        show_vip: false,
                        show_level: false,
                        show_author_liked: false,
                        inline_thread_root: None,
                        replying_to: None,
                        selected: None,
                        pending_reveal: None,
                        keyboard_reveal: None,
                        history_anchor: None,
                        thread_opener: Some(self.id),
                        thread_opener_focused: Some(self.id),
                        thread_open_reveal: false,
                        thread_reply_reveal: false,
                    }))
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let id = Id::new(1).unwrap();
        let layout = FeedLayout::default();
        {
            let mut state = layout.state.borrow_mut();
            state.entries = vec![FeedEntry { source: RowSource::Page(0), id }];
            state.index_by_id = HashMap::from([(id, 0)]);
            state.heights.rebuild([px(0.)]);
            state.measured_epoch = vec![1];
        }
        let parent = app.update(|cx| {
            cx.new(|_| FeedParent {
                id,
                state: layout.state.clone(),
                relayout_pending: layout.relayout_pending.clone(),
                shortcuts_version: 1,
            })
        });
        let (_, cx) = app.add_window_view(|window, cx| Root::new(parent.clone(), window, cx));
        cx.run_until_parked();

        let (host, slot) = layout
            .state
            .borrow()
            .rows
            .get(&id)
            .and_then(|cache| cache.host.clone())
            .unwrap();
        let host_id = host.entity_id();
        let notifies = Rc::new(Cell::new(0usize));
        cx.update({
            let host = host.clone();
            let notifies = notifies.clone();
            move |_, cx| {
                cx.observe(&host, move |_, _| notifies.set(notifies.get() + 1)).detach();
            }
        });

        {
            let mut state = layout.state.borrow_mut();
            let cache = state.rows.get_mut(&id).unwrap();
            cache.last_sig = Some(sample_signature(1));
        }
        slot.borrow_mut().rendered = false;

        cx.update(|_, cx| {
            parent.update(cx, |view, cx| {
                view.shortcuts_version = 2;
                cx.notify();
            });
        });
        cx.run_until_parked();

        assert!(notifies.get() >= 1);
        assert!(slot.borrow().rendered);
        assert_eq!(
            layout
                .state
                .borrow()
                .rows
                .get(&id)
                .and_then(|cache| cache.host.as_ref().map(|(entity, _)| entity.entity_id())),
            Some(host_id)
        );
    }

    #[test]
    fn delayed_async_assets_repaint_cached_row_hosts_inside_cached_sidebar() {
        use gpui_kit::{Asset, Context, StyleRefinement, TestAppContext, TestDispatcher, component::Root};
        use std::{
            future::Future,
            hash::{Hash, Hasher},
            pin::Pin,
            sync::{
                Arc, Mutex,
                atomic::{AtomicBool, Ordering},
            },
            task::{Context as TaskContext, Poll, Waker},
        };

        #[derive(Clone, Default)]
        struct Gate(Arc<Mutex<(bool, Option<Waker>)>>);
        impl Gate {
            fn open(&self) {
                let mut guard = self.0.lock().unwrap();
                guard.0 = true;
                if let Some(waker) = guard.1.take() {
                    waker.wake();
                }
            }
        }
        impl Future for Gate {
            type Output = bool;
            fn poll(self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<bool> {
                let mut guard = self.0.lock().unwrap();
                if guard.0 {
                    Poll::Ready(true)
                } else {
                    guard.1 = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        }

        #[derive(Clone)]
        struct DelayedAssetSource {
            id: usize,
            gate: Gate,
        }
        impl Hash for DelayedAssetSource {
            fn hash<H: Hasher>(&self, state: &mut H) {
                self.id.hash(state);
            }
        }
        impl PartialEq for DelayedAssetSource {
            fn eq(&self, other: &Self) -> bool {
                self.id == other.id
            }
        }
        impl Eq for DelayedAssetSource {}

        struct DelayedAsset;
        impl Asset for DelayedAsset {
            type Source = DelayedAssetSource;
            type Output = bool;
            fn load(source: Self::Source, _: &mut App) -> impl Future<Output = bool> + Send + 'static {
                source.gate
            }
        }

        struct RowHostView {
            pending: Rc<RefCell<Option<AnyElement>>>,
            source: DelayedAssetSource,
            painted_ready: Arc<AtomicBool>,
        }
        impl Render for RowHostView {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let pending = self.pending.clone();
                let source = self.source.clone();
                let painted_ready = self.painted_ready.clone();
                canvas(
                    move |bounds, window, cx| {
                        let mut el = pending.borrow_mut().take().unwrap_or_else(|| {
                            let source = source.clone();
                            let painted_ready = painted_ready.clone();
                            canvas(
                                move |_, window, cx| window.use_asset::<DelayedAsset>(&source, cx),
                                move |_, loaded, _, _| {
                                    if loaded == Some(true) {
                                        painted_ready.store(true, Ordering::SeqCst);
                                    }
                                },
                            )
                            .size_full()
                            .into_any_element()
                        });
                        el.layout_as_root(
                            size(
                                AvailableSpace::Definite(bounds.size.width),
                                AvailableSpace::MaxContent,
                            ),
                            window,
                            cx,
                        );
                        el.prepaint_at(bounds.origin, window, cx);
                        el
                    },
                    |_, mut el, window, cx| el.paint(window, cx),
                )
                .size_full()
            }
        }

        #[derive(Clone)]
        struct RowEntry {
            host: Entity<RowHostView>,
            pending: Rc<RefCell<Option<AnyElement>>>,
            source: DelayedAssetSource,
            painted_ready: Arc<AtomicBool>,
        }

        struct FeedView {
            hosts: Vec<RowEntry>,
            initialized: bool,
        }
        impl Render for FeedView {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let hosts = self.hosts.clone();
                let first_time = !self.initialized;
                self.initialized = true;
                canvas(
                    move |bounds, window, cx| {
                        let mut els = Vec::new();
                        for (ix, entry) in hosts.iter().enumerate() {
                            if first_time {
                                let source = entry.source.clone();
                                let painted_ready = entry.painted_ready.clone();
                                *entry.pending.borrow_mut() = Some(
                                    canvas(
                                        move |_, window, cx| {
                                            window.use_asset::<DelayedAsset>(&source, cx)
                                        },
                                        move |_, loaded, _, _| {
                                            if loaded == Some(true) {
                                                painted_ready.store(true, Ordering::SeqCst);
                                            }
                                        },
                                    )
                                    .w(px(300.))
                                    .h(px(40.))
                                    .into_any_element(),
                                );
                            }
                            let mut el = entry
                                .host
                                .clone()
                                .cached(StyleRefinement::default().w(px(300.)).h(px(40.)))
                                .into_any_element();
                            window.with_id(("comment-feed-row", ix), |window| {
                                el.prepaint_as_root(
                                    point(bounds.left(), bounds.top() + px(ix as f32 * 40.)),
                                    size(px(300.), px(40.)).into(),
                                    window,
                                    cx,
                                );
                            });
                            els.push((ix, el));
                        }
                        els
                    },
                    |_, mut els, window, cx| {
                        for (ix, el) in &mut els {
                            window.with_id(("comment-feed-row", *ix), |window| {
                                el.paint(window, cx);
                            });
                        }
                    },
                )
                .w(px(300.))
                .h(px(240.))
            }
        }

        struct CachedSidebar(Entity<FeedView>);
        impl Render for CachedSidebar {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().size_full().child(
                    self.0
                        .clone()
                        .cached(StyleRefinement::default().w(px(300.)).h(px(240.))),
                )
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let shared_gates = [Gate::default(), Gate::default(), Gate::default()];
        let mut flags = Vec::new();
        let sidebar = app.update(|cx| {
            let mut hosts = Vec::new();
            for row in 0..6 {
                let id = row % shared_gates.len();
                let source = DelayedAssetSource { id, gate: shared_gates[id].clone() };
                let painted_ready = Arc::new(AtomicBool::new(false));
                let pending = Rc::new(RefCell::new(None));
                let host = cx.new(|_| RowHostView {
                    pending: pending.clone(),
                    source: source.clone(),
                    painted_ready: painted_ready.clone(),
                });
                hosts.push(RowEntry {
                    host,
                    pending,
                    source,
                    painted_ready: painted_ready.clone(),
                });
                flags.push(painted_ready);
            }
            let feed = cx.new(|_| FeedView { hosts, initialized: false });
            cx.new(|_| CachedSidebar(feed))
        });
        let (_, cx) = app.add_window_view(|window, cx| Root::new(sidebar.clone(), window, cx));
        cx.run_until_parked();
        assert!(flags.iter().all(|f| !f.load(Ordering::SeqCst)));

        shared_gates[2].open();
        cx.run_until_parked();
        assert_eq!(
            flags.iter().map(|f| f.load(Ordering::SeqCst)).collect::<Vec<_>>(),
            [false, false, true, false, false, true]
        );

        shared_gates[0].open();
        shared_gates[1].open();
        cx.run_until_parked();
        assert!(flags.iter().all(|f| f.load(Ordering::SeqCst)));
    }
}
