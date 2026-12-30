use super::{Browser, FeedLoad, Load};
use futures_util::{StreamExt, future::poll_fn, stream::FuturesUnordered};
use nsh_core::prelude::*;
use std::{
    future::Future,
    ops::Range,
    task::{Context, Poll, Waker},
};

pub(super) const INITIAL_BLOCKS: usize = 2;
pub(super) const LOOKAHEAD_LINES: usize = 2;

#[derive(Default)]
struct WakeState {
    version: u64,
    waker: Option<Waker>,
}

impl WakeState {
    fn notify(&mut self) {
        self.version = self.version.wrapping_add(1);
        if let Some(waker) = self.waker.take() {
            waker.wake();
        }
    }

    fn poll_changed(&mut self, seen: u64, cx: &mut Context<'_>) -> Poll<()> {
        if self.version != seen {
            Poll::Ready(())
        } else {
            self.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct DemandWake(Stored<WakeState>);

impl DemandWake {
    pub(super) fn new() -> Self {
        Self(stored(WakeState::default()))
    }

    pub(super) fn version(self) -> u64 {
        self.0.with(|state| state.version)
    }

    pub(super) fn notify(self) {
        self.0.with(WakeState::notify);
    }

    pub(super) fn schedule(self, b: Browser, pending: bool, jumped: bool, resume: impl FnOnce()) {
        if jumped
            && b.load.with_untracked(|load| {
                matches!(
                    load,
                    FeedLoad::Loading {
                        mode: Load::Open,
                        ..
                    }
                )
            })
        {
            b.request.cancel();
            b.load.set(FeedLoad::Idle);
        }
        if pending {
            if b.load.with_untracked(FeedLoad::is_loading) {
                self.notify();
            } else {
                resume();
            }
        }
    }

    pub(super) async fn next<Fut: Future>(
        self,
        requests: &mut FuturesUnordered<Fut>,
        seen: u64,
        limit: usize,
    ) -> Option<Fut::Output> {
        next_or_wake(requests, limit, |cx| {
            self.0.with(|state| state.poll_changed(seen, cx))
        })
        .await
    }
}

async fn next_or_wake<Fut: Future>(
    requests: &mut FuturesUnordered<Fut>,
    limit: usize,
    mut poll_changed: impl FnMut(&mut Context<'_>) -> Poll<()>,
) -> Option<Fut::Output> {
    poll_fn(|cx| {
        if let Poll::Ready(item) = requests.poll_next_unpin(cx) {
            return Poll::Ready(item);
        }
        if requests.len() < limit && poll_changed(cx).is_ready() {
            return Poll::Ready(None);
        }
        Poll::Pending
    })
    .await
}

pub(super) fn reset_viewable_to_top(viewable: Stored<Option<(usize, usize)>>) {
    viewable.with(|range| {
        if range.is_some_and(|(first, _)| first > 0) {
            *range = None;
        }
    });
}

pub(super) fn keep_top_floor(window: &mut Range<usize>, first: usize, block_count: usize) {
    if first == 0 && window.start == 0 {
        let floor = INITIAL_BLOCKS.min(block_count);
        if window.end < floor {
            window.end = floor;
        }
    }
}

pub(super) fn allows_lookahead(previous: Option<(usize, usize)>, current: (usize, usize)) -> bool {
    !previous.is_some_and(|(pf, pl)| {
        current.0 <= pf && current.1 <= pl && (current.0 < pf || current.1 < pl)
    })
}

pub(super) struct ViewportUpdate {
    pub(super) window: Range<usize>,
    pub(super) lookahead: Option<usize>,
    pub(super) jumped: bool,
}

pub(super) fn viewport_window<L>(
    current: Range<usize>,
    block_count: usize,
    lines: &[L],
    visible: (usize, usize),
    lookahead_allowed: bool,
    block_at: impl Fn(&L) -> Option<usize>,
    is_heading: impl Fn(&L, usize) -> bool,
) -> ViewportUpdate {
    if block_count == 0 {
        return ViewportUpdate {
            window: 0..0,
            lookahead: None,
            jumped: false,
        };
    }
    let (first, last) = visible;
    let last = last.min(lines.len().saturating_sub(1));
    let start = lines.get(first).and_then(&block_at).unwrap_or(0);
    let end = lines.get(last).and_then(&block_at).unwrap_or(start);
    let lookahead = (end + 1 < block_count
        && lookahead_allowed
        && lines
            .iter()
            .skip(last + 1)
            .take(LOOKAHEAD_LINES)
            .any(|line| is_heading(line, end + 1)))
    .then_some(end + 1);
    let jumped = start >= current.end || end < current.start;
    let window = start..(end + 1 + usize::from(lookahead.is_some())).min(block_count);
    ViewportUpdate {
        window,
        lookahead,
        jumped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::future::LocalBoxFuture;
    use std::{cell::RefCell, rc::Rc};

    #[derive(Clone, Default)]
    struct Gate(Rc<RefCell<(bool, Option<Waker>)>>);

    impl Gate {
        fn release(&self) {
            let waker = {
                let mut state = self.0.borrow_mut();
                state.0 = true;
                state.1.take()
            };
            if let Some(waker) = waker {
                waker.wake();
            }
        }
    }

    impl Future for Gate {
        type Output = ();

        fn poll(self: std::pin::Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
            let mut state = self.0.borrow_mut();
            if state.0 {
                Poll::Ready(())
            } else {
                state.1 = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }

    #[test]
    fn allows_lookahead_on_initial_stationary_and_bottom_growth_but_not_upward_scroll() {
        assert!(allows_lookahead(None, (0, 4)));
        assert!(allows_lookahead(Some((0, 4)), (0, 4)));
        assert!(allows_lookahead(Some((0, 4)), (0, 5)));
        assert!(allows_lookahead(Some((0, 4)), (1, 4)));
        assert!(allows_lookahead(Some((0, 4)), (1, 5)));
        assert!(!allows_lookahead(Some((8, 9)), (5, 6)));
        assert!(!allows_lookahead(Some((5, 7)), (5, 6)));
        assert!(!allows_lookahead(Some((5, 7)), (4, 7)));
    }

    #[test]
    fn wake_dispatches_second_slot_while_first_block_is_still_in_flight() {
        let gate0 = Gate::default();
        let wake = Rc::new(RefCell::new(WakeState::default()));
        let demand = Rc::new(RefCell::new(vec![0usize]));
        let completed = Rc::new(RefCell::new(Vec::<usize>::new()));

        let gate0_run = gate0.clone();
        let wake_run = wake.clone();
        let demand_run = demand.clone();
        let completed_run = completed.clone();

        let mut loader = Box::pin(async move {
            let mut active = std::collections::HashSet::new();
            let mut requests: FuturesUnordered<LocalBoxFuture<'static, usize>> =
                FuturesUnordered::new();
            loop {
                let seen = wake_run.borrow().version;
                while requests.len() < 2 {
                    let next =
                        demand_run.borrow().iter().copied().find(|id| {
                            !active.contains(id) && !completed_run.borrow().contains(id)
                        });
                    let Some(id) = next else { break };
                    active.insert(id);
                    if id == 0 {
                        let gate = gate0_run.clone();
                        requests.push(Box::pin(async move {
                            gate.await;
                            0
                        }));
                    } else {
                        requests.push(Box::pin(async move { id }));
                    }
                }
                if requests.is_empty() {
                    break;
                }
                let Some(done) = next_or_wake(&mut requests, 2, |cx| {
                    wake_run.borrow_mut().poll_changed(seen, cx)
                })
                .await
                else {
                    continue;
                };
                active.remove(&done);
                completed_run.borrow_mut().push(done);
            }
        });

        let waker = futures_util::task::noop_waker();
        let mut cx = Context::from_waker(&waker);
        assert!(loader.as_mut().poll(&mut cx).is_pending());
        assert!(completed.borrow().is_empty());

        demand.borrow_mut().push(1);
        wake.borrow_mut().notify();
        assert!(loader.as_mut().poll(&mut cx).is_pending());
        assert_eq!(*completed.borrow(), vec![1]);

        gate0.release();
        assert!(loader.as_mut().poll(&mut cx).is_ready());
        assert_eq!(*completed.borrow(), vec![1, 0]);
    }
}
