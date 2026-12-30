use crate::BackgroundProgress;
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "phase", rename_all = "camelCase")]
pub enum Download {
    Idle,
    Waiting {
        remaining: usize,
    },
    Queued {
        remaining: usize,
    },
    Transferring {
        remaining: usize,
        title: Option<String>,
        percent: Option<u8>,
    },
}

impl From<BackgroundProgress> for Download {
    fn from(snapshot: BackgroundProgress) -> Self {
        let remaining = snapshot.active_count;
        if !snapshot.active || remaining == 0 {
            return Self::Idle;
        }
        if snapshot.waiting_for_wifi {
            return Self::Waiting { remaining };
        }
        if !snapshot.transferring {
            return Self::Queued { remaining };
        }
        let percent = snapshot
            .total
            .filter(|total| *total > 0)
            .map(|total| ((u128::from(snapshot.bytes) * 100 / u128::from(total)).min(100)) as u8);
        Self::Transferring {
            remaining,
            title: snapshot.current_title,
            percent,
        }
    }
}

pub struct Downloads {
    events: async_channel::Receiver<Download>,
    last: Option<Download>,
}

impl Downloads {
    pub(crate) fn channel() -> (impl Fn(BackgroundProgress) + Send + Sync + 'static, Self) {
        let (tx, events) = async_channel::bounded(1);
        let send = move |snapshot: BackgroundProgress| {
            let _ = tx.force_send(Download::from(snapshot));
        };
        (send, Self { events, last: None })
    }

    pub async fn next_change(&mut self) -> Option<Download> {
        while let Ok(next) = self.events.recv().await {
            if self.last.as_ref() != Some(&next) {
                self.last = Some(next.clone());
                return Some(next);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transfer() -> BackgroundProgress {
        BackgroundProgress {
            active: true,
            transferring: true,
            active_count: 2,
            bytes: 400,
            total: Some(1000),
            ..Default::default()
        }
    }

    #[test]
    fn only_an_active_transfer_advertises_progress() {
        let mut progress = transfer();
        progress.bytes = u64::MAX;
        progress.total = Some(u64::MAX);
        let view = serde_json::json!(Download::from(progress.clone()));
        assert_eq!(
            view,
            serde_json::json!({"phase":"transferring","remaining":2,"title":null,"percent":100})
        );
        progress.total = Some(0);
        assert!(matches!(
            Download::from(progress.clone()),
            Download::Transferring { percent: None, .. }
        ));
        progress.transferring = false;
        assert_eq!(
            Download::from(progress.clone()),
            Download::Queued { remaining: 2 }
        );
        progress.waiting_for_wifi = true;
        assert_eq!(Download::from(progress), Download::Waiting { remaining: 2 });
    }

    #[test]
    fn same_percent_is_silent_and_a_busy_receiver_still_observes_stop() {
        let (send, mut stream) = Downloads::channel();
        futures_executor::block_on(async {
            send(transfer());
            assert_eq!(stream.next_change().await, Some(transfer().into()));
            let next = BackgroundProgress {
                bytes: 401,
                ..transfer()
            };
            assert_eq!(Download::from(next.clone()), transfer().into());
            send(next);
            send(BackgroundProgress::default());
            assert_eq!(stream.next_change().await, Some(Download::Idle));
            send(BackgroundProgress::default());
            drop(send);
            assert_eq!(stream.next_change().await, None);
        });
    }
}
