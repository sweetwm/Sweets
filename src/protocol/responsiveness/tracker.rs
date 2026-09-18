use std::{collections::HashMap, hash::Hash, time::Duration};

/// how long a client may take to answer a ping before it is unresponsive
pub(crate) const PING_TIMEOUT: Duration = Duration::from_secs(5);

/// ping state per client. An entry exists only while a ping is unanswered,
/// client that always answers holds nothing
#[derive(Debug)]
pub(crate) struct PingTracker<C> {
    clients: HashMap<C, ClientPing>,
    next_generation: u64,
    deadlines: Vec<(C, u64)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ClientPing {
    Pending { generation: u64 },
    Unresponsive,
}

impl<C> Default for PingTracker<C> {
    fn default() -> Self {
        Self {
            clients: HashMap::new(),
            next_generation: 0,
            deadlines: Vec::new(),
        }
    }
}

impl<C: Clone + Eq + Hash> PingTracker<C> {
    /// new ping may go out. One is already out while an entry exists
    pub(crate) fn may_ping(&self, client: &C) -> bool {
        !self.clients.contains_key(client)
    }

    /// records a ping that was sent and queues its deadline
    pub(crate) fn sent(&mut self, client: C) {
        self.next_generation += 1;
        let generation = self.next_generation;
        self.clients
            .insert(client.clone(), ClientPing::Pending { generation });
        self.deadlines.push((client, generation));
    }

    pub(crate) fn take_deadlines(&mut self) -> Vec<(C, u64)> {
        std::mem::take(&mut self.deadlines)
    }

    /// a deadline fired. True only when this makes the client unresponsive
    pub(crate) fn expired(&mut self, client: &C, generation: u64) -> bool {
        let Some(state) = self.clients.get_mut(client) else {
            return false;
        };
        if *state != (ClientPing::Pending { generation }) {
            return false;
        }
        *state = ClientPing::Unresponsive;
        true
    }

    /// the client answered. True when it had been marked unresponsive
    pub(crate) fn answered(&mut self, client: &C) -> bool {
        self.clients.remove(client) == Some(ClientPing::Unresponsive)
    }

    #[cfg(test)]
    fn is_unresponsive(&self, client: &C) -> bool {
        self.clients.get(client) == Some(&ClientPing::Unresponsive)
    }

    /// drops clients that no longer exist
    pub(crate) fn retain(&mut self, mut alive: impl FnMut(&C) -> bool) {
        self.clients.retain(|client, _| alive(client));
    }
}

#[cfg(test)]
mod tests {
    use super::PingTracker;

    fn sent(tracker: &mut PingTracker<u8>, client: u8) -> u64 {
        tracker.sent(client);
        tracker
            .take_deadlines()
            .into_iter()
            .find_map(|(owner, generation)| (owner == client).then_some(generation))
            .unwrap_or_default()
    }

    #[test]
    fn a_missed_deadline_marks_and_one_pong_clears() {
        let mut tracker = PingTracker::default();
        let generation = sent(&mut tracker, 1);
        assert!(!tracker.may_ping(&1));
        assert!(!tracker.is_unresponsive(&1));
        assert!(tracker.expired(&1, generation));
        assert!(tracker.is_unresponsive(&1));
        // still unanswered, so no second ping can go out
        assert!(!tracker.may_ping(&1));
        assert!(tracker.answered(&1));
        assert!(!tracker.is_unresponsive(&1));
        assert!(tracker.may_ping(&1));
    }

    #[test]
    fn an_answered_ping_never_becomes_unresponsive() {
        let mut tracker = PingTracker::default();
        let generation = sent(&mut tracker, 1);
        assert!(!tracker.answered(&1));
        assert!(!tracker.expired(&1, generation));
        assert!(!tracker.is_unresponsive(&1));
    }

    #[test]
    fn a_stale_deadline_is_ignored() {
        let mut tracker = PingTracker::default();
        let first = sent(&mut tracker, 1);
        tracker.answered(&1);
        let second = sent(&mut tracker, 1);
        assert!(!tracker.expired(&1, first));
        assert!(!tracker.is_unresponsive(&1));
        assert!(tracker.expired(&1, second));
        assert!(!tracker.expired(&1, second));
    }

    #[test]
    fn clients_are_independent_and_pruned() {
        let mut tracker = PingTracker::default();
        let one = sent(&mut tracker, 1);
        sent(&mut tracker, 2);
        assert!(tracker.expired(&1, one));
        assert!(tracker.is_unresponsive(&1));
        assert!(!tracker.is_unresponsive(&2));
        tracker.retain(|client| *client != 1);
        assert!(!tracker.is_unresponsive(&1));
        assert!(!tracker.may_ping(&2));
    }
}
