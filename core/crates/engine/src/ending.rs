//! Why a session ended, as one word for the person who was in it.
//!
//! The side that stops a session says why in `session.end` (the "detail"). The server keeps
//! that next to its own reason and passes both on. This module turns the two into the one
//! reason an app shows, and remembers which sessions this computer closed itself so that
//! their end is reported once.

use std::collections::VecDeque;

use uuid::Uuid;

/// What an endpoint may say when it stops a session. Nothing else is sent or believed.
pub const DETAILS: &[&str] = &[
    "lease_expired",
    "peer_unverified",
    "unattended_refused",
    "connection_failed",
    "connection_lost",
    "permission_missing",
    "capture_failed",
    "app_closed",
    "unenrolled",
    "unattended_off",
    "unknown",
];

/// The one reason to show for an ended session, from the server's reason and the detail the
/// stopping side gave. A detail only explains "an endpoint stopped it": what the server
/// decided itself (a time limit, a revoked device) stands as it is.
pub fn final_reason(reason: &str, detail: &str) -> String {
    if detail.is_empty() || !matches!(reason, "ended_by_host" | "ended_by_controller") {
        return reason.to_owned();
    }
    if DETAILS.contains(&detail) { detail.to_owned() } else { "unknown".to_owned() }
}

/// The sessions this computer closed itself, newest last. The server's word that such a
/// session ended arrives afterwards and must not be reported as a second ending.
#[derive(Default)]
pub struct Closed(VecDeque<Uuid>);

impl Closed {
    const KEPT: usize = 64;

    pub fn note(&mut self, id: Uuid) {
        if self.0.len() == Self::KEPT {
            self.0.pop_front();
        }
        self.0.push_back(id);
    }

    pub fn seen(&self, id: Uuid) -> bool {
        self.0.contains(&id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_detail_wins_over_the_servers_generic_reason() {
        assert_eq!(final_reason("ended_by_host", "capture_failed"), "capture_failed");
        assert_eq!(final_reason("ended_by_controller", "connection_failed"), "connection_failed");
    }

    #[test]
    fn no_detail_keeps_the_reason() {
        assert_eq!(final_reason("ended_by_host", ""), "ended_by_host");
        assert_eq!(final_reason("max_duration", ""), "max_duration");
    }

    #[test]
    fn a_detail_never_replaces_a_reason_the_server_decided() {
        assert_eq!(final_reason("device_revoked", "capture_failed"), "device_revoked");
    }

    #[test]
    fn an_unlisted_detail_is_unknown() {
        assert_eq!(final_reason("ended_by_host", "rm -rf"), "unknown");
    }

    #[test]
    fn every_detail_is_listed_once() {
        for detail in DETAILS {
            assert_eq!(DETAILS.iter().filter(|d| d == &detail).count(), 1);
            assert_eq!(final_reason("ended_by_host", detail), *detail);
        }
    }

    #[test]
    fn closed_remembers_64_and_forgets_the_oldest() {
        let mut closed = Closed::default();
        let ids: Vec<Uuid> = (0..65).map(|_| Uuid::new_v4()).collect();
        for id in &ids {
            closed.note(*id);
        }
        assert!(!closed.seen(ids[0]));
        assert!(closed.seen(ids[1]));
        assert!(closed.seen(ids[64]));
    }
}
