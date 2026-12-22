//! Messages on their way to the server.
//!
//! The connection to the server is made anew every few minutes, when its token runs out, and
//! after every interruption. What is said in between waits here and is sent, in order, when the
//! connection is back: a lost word would stall a session that is being set up, end one that
//! works, or leave one open that has ended.

use std::{
    collections::{HashSet, VecDeque},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use remvanta_protocol::wire::Envelope;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use uuid::Uuid;

/// How long a message is worth sending. The server gives up on a session's setup after 30 s.
const WAITS_FOR: Duration = Duration::from_secs(30);
/// Far more than one session's setup needs.
const MOST: usize = 256;

pub(crate) type Dated = (Instant, Envelope);

#[derive(Default)]
struct Inner {
    link: Option<UnboundedSender<Dated>>,
    waiting: VecDeque<Dated>,
    /// The requests whose answer went to `link`.
    answered: HashSet<Uuid>,
}

impl Inner {
    /// Hands a message to the connection. When there is none, it waits.
    fn pass(&mut self, dated: Dated) {
        let answer = dated.1.session_id.filter(|_| dated.1.kind == "session.decision");
        match &self.link {
            Some(link) => match link.send(dated) {
                Ok(()) => self.answered.extend(answer),
                Err(unsent) => self.wait(unsent.0),
            },
            None => self.wait(dated),
        }
    }

    fn wait(&mut self, dated: Dated) {
        // A lease is renewed every few seconds anyway.
        if dated.1.kind == "lease.renew" {
            return;
        }
        if self.waiting.len() == MOST {
            self.waiting.pop_front();
        }
        self.waiting.push_back(dated);
    }
}

#[derive(Clone, Default)]
pub(crate) struct Outbox(Arc<Mutex<Inner>>);

impl Outbox {
    pub fn send(&self, envelope: Envelope) {
        self.0.lock().expect("outbox").pass((Instant::now(), envelope));
    }

    /// The connection is up: what waited goes out first.
    pub fn open(&self) -> UnboundedReceiver<Dated> {
        let (sender, receiver) = unbounded_channel();
        let mut inner = self.0.lock().expect("outbox");
        inner.link = Some(sender);
        inner.answered.clear();
        for dated in std::mem::take(&mut inner.waiting) {
            if dated.0.elapsed() < WAITS_FOR {
                inner.pass(dated);
            }
        }
        receiver
    }

    /// Whether the answer to this request went to the connection that is up now. The server
    /// may ask once more before it reads it.
    pub fn answered(&self, session: Uuid) -> bool {
        self.0.lock().expect("outbox").answered.contains(&session)
    }

    /// The connection is gone. `unsent` is a message that could not be written; it and what
    /// was still queued wait for the next connection.
    pub fn close(&self, mut receiver: UnboundedReceiver<Dated>, unsent: Option<Dated>) {
        // Under the lock, so that nothing said now slips in between.
        let mut inner = self.0.lock().expect("outbox");
        inner.link = None;
        for dated in unsent.into_iter().chain(std::iter::from_fn(|| receiver.try_recv().ok())) {
            inner.wait(dated);
        }
    }

    /// Another server, or none: nothing said to the old one goes to it.
    pub fn clear(&self) {
        *self.0.lock().expect("outbox") = Inner::default();
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn say(kind: &str) -> Envelope {
        Envelope::new(kind, None, json!({}))
    }

    fn kinds(receiver: &mut UnboundedReceiver<Dated>) -> Vec<String> {
        std::iter::from_fn(|| receiver.try_recv().ok()).map(|(_, e)| e.kind).collect()
    }

    #[test]
    fn what_is_said_while_the_connection_is_made_anew_is_sent_after_it() {
        let outbox = Outbox::default();
        let first = outbox.open();
        outbox.close(first, None);
        outbox.send(say("rtc.hello"));
        outbox.send(say("rtc.ice"));
        let mut second = outbox.open();
        outbox.send(say("rtc.state"));
        assert_eq!(kinds(&mut second), ["rtc.hello", "rtc.ice", "rtc.state"]);
        outbox.close(second, None);
        assert!(kinds(&mut outbox.open()).is_empty(), "sent once only");
    }

    #[test]
    fn what_was_not_written_yet_keeps_its_place() {
        let outbox = Outbox::default();
        let mut first = outbox.open();
        for kind in ["one", "two", "three"] {
            outbox.send(say(kind));
        }
        let failed = first.try_recv().ok();
        outbox.close(first, failed);
        outbox.send(say("four"));
        assert_eq!(kinds(&mut outbox.open()), ["one", "two", "three", "four"]);
    }

    #[test]
    fn a_renewal_of_the_lease_is_not_kept() {
        // It is said again every few seconds anyway.
        let outbox = Outbox::default();
        outbox.send(say("lease.renew"));
        outbox.send(say("session.end"));
        assert_eq!(kinds(&mut outbox.open()), ["session.end"]);
    }

    #[test]
    fn old_messages_and_too_many_are_dropped() {
        let outbox = Outbox::default();
        let long_ago = Instant::now().checked_sub(WAITS_FOR + Duration::from_secs(1)).expect("the clock runs for longer");
        let old = outbox.open();
        outbox.close(old, Some((long_ago, say("old"))));
        for n in 0..MOST + 5 {
            outbox.send(say(&n.to_string()));
        }
        let kept = kinds(&mut outbox.open());
        assert_eq!((kept.len(), kept[0].as_str()), (MOST, "5"));
    }

    #[test]
    fn an_answer_counts_as_given_while_its_connection_lasts() {
        let answer = |id| Envelope::new("session.decision", Some(id), json!({}));
        let (early, late, other) = (Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3));
        let outbox = Outbox::default();
        outbox.send(answer(early));
        let mut first = outbox.open();
        outbox.send(answer(late));
        outbox.send(Envelope::new("session.end", Some(other), json!({})));
        assert!(outbox.answered(early) && outbox.answered(late));
        assert!(!outbox.answered(other));
        // The first was written, the second was not: only the second is sure to arrive.
        first.try_recv().expect("the first answer");
        outbox.close(first, None);
        let _second = outbox.open();
        assert!(!outbox.answered(early), "it may be lost, so the person is asked again");
        assert!(outbox.answered(late));
    }

    #[test]
    fn nothing_goes_to_another_server() {
        let outbox = Outbox::default();
        outbox.send(say("session.end"));
        outbox.clear();
        assert!(kinds(&mut outbox.open()).is_empty());
    }
}
