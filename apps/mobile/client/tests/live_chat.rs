//! Optional, isolated guest subscription. Only aggregate counts leave this test.
mod common;

use std::{
    future::Future,
    num::NonZeroU32,
    pin::pin,
    sync::Arc,
    task::{Context, Poll, Wake, Waker},
    thread,
    time::{Duration, Instant},
};

use common::{guest, public};
use mobile_client::{live, live_chat};

struct Notify(thread::Thread);
impl Wake for Notify {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

fn wait<T>(future: impl Future<Output = T>, deadline: Instant) -> Option<T> {
    let mut future = pin!(future);
    let waker = Waker::from(Arc::new(Notify(thread::current())));
    let mut cx = Context::from_waker(&waker);
    loop {
        let remaining = deadline.checked_duration_since(Instant::now())?;
        if let Poll::Ready(result) = future.as_mut().poll(&mut cx) {
            return Some(result);
        }
        thread::park_timeout(remaining);
    }
}

#[test]
#[ignore = "requires a public live room and guest websocket access"]
fn receives_guest_messages_and_closes_the_subscription() -> Result<(), &'static str> {
    let (_roots, app) = guest()?;
    let mut page = public(live::page(&app, live::Browse::Hot, NonZeroU32::MIN))?;
    page.rooms
        .sort_by_key(|room| std::cmp::Reverse(room.online));
    let mut received = 0;
    let mut events = 0;
    let mut diagnostic = None;
    for room in page.rooms.iter().filter(|room| room.live).take(2) {
        let mut sub = public(live_chat::subscribe(&app, room.room))?;
        let deadline = Instant::now() + Duration::from_secs(25);
        while wait(sub.next(), deadline) == Some(true) {
            events += 1 + sub.drain();
            let snapshot = sub.snapshot(5);
            diagnostic = snapshot.diagnostic.or(diagnostic);
            received += snapshot.rows.len() + snapshot.highlights.len();
            if received > 0 {
                break;
            }
            if matches!(
                snapshot.status,
                live_chat::Status::Unavailable | live_chat::Status::Closed
            ) {
                break;
            }
        }
        drop(sub);
        if received > 0 {
            break;
        }
    }
    eprintln!(
        "received={received} events={events} diagnostic={}",
        diagnostic.unwrap_or("none")
    );
    if received == 0 {
        return Err("no guest messages within the bounded window");
    }
    Ok(())
}
