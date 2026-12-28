use super::{AppEvent, EventBody, EventBus};
use tokio::sync::broadcast::{self, error::RecvError};

const CAPACITY: usize = 1024;

/// Bounded fan-out. A slow subscriber loses the oldest events and is told so.
pub struct BroadcastBus {
    sender: broadcast::Sender<AppEvent>,
}

impl Default for BroadcastBus {
    fn default() -> Self {
        Self {
            sender: broadcast::channel(CAPACITY).0,
        }
    }
}

impl BroadcastBus {
    pub fn subscribe(&self) -> Subscription {
        Subscription(self.sender.subscribe())
    }
}

impl EventBus for BroadcastBus {
    fn publish(&self, body: EventBody) {
        // An error only means nobody is listening.
        let _ = self.sender.send(AppEvent::new(body));
    }
}

pub struct Subscription(broadcast::Receiver<AppEvent>);

impl Subscription {
    pub async fn next(&mut self) -> Option<AppEvent> {
        match self.0.recv().await {
            Ok(event) => Some(event),
            Err(RecvError::Lagged(_)) => Some(AppEvent::new(EventBody::EventsMissed)),
            Err(RecvError::Closed) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn slow_subscribers_are_told_they_missed_events() {
        let bus = BroadcastBus::default();
        let mut events = bus.subscribe();
        for _ in 0..CAPACITY * 3 {
            bus.publish(EventBody::EventsMissed);
        }
        let mut received = 0;
        while let Ok(Some(event)) =
            tokio::time::timeout(std::time::Duration::from_millis(20), events.next()).await
        {
            assert!(matches!(event.body, EventBody::EventsMissed));
            received += 1;
        }
        assert_eq!(received, CAPACITY + 1);
    }
}
