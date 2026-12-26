//! When this computer comes back to the server after a connection to it ended.
//!
//! A computer the server does not want comes back more rarely, but every five minutes at least: a
//! server that was restored from a backup may know it again, and a refusal proves nothing about who
//! said it, so a false one must not keep a computer away for long. A server from 0.11 on does not count
//! computers it removed or does not know. An older one counts every refused sign-in by address, and
//! shuts the door for every computer behind that address when there are too many.

use std::time::Duration;

use anyhow::Result;
use remvanta_protocol as protocol;

use super::Over;
use crate::api::ApiError;

/// The longest wait between two tries when the server cannot be reached.
const AWAY: Duration = Duration::from_secs(30);
/// The wait after the first, second, ... refused sign-in. The last one stays.
const REFUSED: [Duration; 3] = [Duration::from_secs(2), Duration::from_secs(30), Duration::from_secs(5 * 60)];
/// The wait after "too many tries" when the server does not say how long.
const BUSY: Duration = Duration::from_secs(60);
/// The longest wait after it, whatever the server says. Asking while the address is shut costs nothing
/// there, and an owner who opens it again should not wait for hours until this computer notices.
const BUSY_MOST: u64 = 5 * 60;
/// So many refused sign-ins in a row are no accident, such as a question that ran out.
const CERTAIN: u32 = 3;

/// The server did not accept this computer's sign-in. Only the sign-in itself counts: any other call
/// can be refused because a token ran out.
#[derive(Debug)]
pub(super) struct Refused(pub ApiError);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for Refused {}

/// How a connection to the server ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ended {
    /// It worked: the server closed it, or it lasted a while.
    Worked,
    /// The network, or a server that is not well.
    Failed,
    Refused,
    /// Too many tries from this address, not only this computer's. Come back after so many seconds.
    Busy(Option<u64>),
}

impl Ended {
    pub(super) fn of(ended: &Result<Over>, lasted: Duration) -> Ended {
        let Err(error) = ended else { return Ended::Worked };
        if error.is::<Refused>() {
            return Ended::Refused;
        }
        match error.downcast_ref::<ApiError>() {
            Some(error) if error.status == 429 => Ended::Busy(error.retry_after),
            _ if lasted > Duration::from_secs(60) => Ended::Worked,
            _ => Ended::Failed,
        }
    }
}

/// How long to wait now. `before`: the last wait. `refusals`: refused sign-ins since one worked, with
/// this one.
pub(super) fn next_wait(before: Duration, how: Ended, refusals: u32) -> Duration {
    match how {
        Ended::Worked => Duration::from_secs(1),
        Ended::Failed => (before * 2).min(AWAY),
        Ended::Refused => REFUSED[(refusals.max(1) as usize - 1).min(REFUSED.len() - 1)],
        Ended::Busy(None) => BUSY,
        Ended::Busy(Some(seconds)) => Duration::from_secs(seconds.clamp(1, BUSY_MOST)),
    }
}

/// The wait with a little more, so that computers that were refused together do not come back together.
pub(super) fn spread(wait: Duration, how: Ended) -> Duration {
    if matches!(how, Ended::Worked | Ended::Failed) {
        return wait;
    }
    let [some] = protocol::random::<1>().unwrap_or_default();
    wait.mul_f64(1.0 + 0.2 * f64::from(some) / 255.0)
}

/// What the app is told after a refused sign-in: `removed`, `unknown`, or nothing yet.
pub(super) fn refused_as(code: &str, refusals: u32) -> Option<&'static str> {
    if code == "DEVICE_REMOVED" { Some("removed") } else { (refusals >= CERTAIN).then_some("unknown") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(wait: Duration) -> u64 {
        assert_eq!(wait.subsec_nanos(), 0);
        wait.as_secs()
    }

    #[test]
    fn a_refused_computer_comes_back_more_rarely_but_every_five_minutes() {
        let mut wait = Duration::from_secs(1);
        for (refusals, expected) in [(1, 2), (2, 30), (3, 300), (4, 300), (u32::MAX, 300)] {
            wait = next_wait(wait, Ended::Refused, refusals);
            assert_eq!(seconds(wait), expected, "refusal {refusals}");
        }
        // The server is away for a moment: that is tried again soon, and the count goes on after it.
        wait = next_wait(wait, Ended::Failed, 6);
        assert_eq!(seconds(wait), 30);
        assert_eq!(seconds(next_wait(wait, Ended::Refused, 7)), 300);
    }

    #[test]
    fn a_server_that_is_away_is_tried_as_before() {
        let mut wait = Duration::from_secs(1);
        for expected in [2, 4, 8, 16, 30, 30] {
            wait = next_wait(wait, Ended::Failed, 0);
            assert_eq!(seconds(wait), expected);
        }
        assert_eq!(seconds(next_wait(wait, Ended::Worked, 0)), 1);
        assert_eq!(seconds(next_wait(wait, Ended::Worked, 4)), 1);
    }

    #[test]
    fn too_many_tries_waits_as_the_server_says_but_five_minutes_at_most() {
        let before = Duration::from_secs(1);
        for (said, expected) in
            [(None, 60), (Some(7), 7), (Some(300), 300), (Some(301), 300), (Some(7200), 300), (Some(0), 1), (Some(u64::MAX), 300)]
        {
            assert_eq!(seconds(next_wait(before, Ended::Busy(said), 0)), expected, "{said:?}");
        }
        assert_eq!(seconds(next_wait(before, Ended::Busy(None), 4)), 60, "however often it was refused before");
    }

    #[test]
    fn only_a_refused_sign_in_counts_as_a_refusal() {
        let error = |status, retry_after| ApiError { status, retry_after, ..ApiError::new("ERROR", "") };
        let (short, long) = (Duration::from_secs(1), Duration::from_secs(61));
        let of = |error: anyhow::Error, lasted| Ended::of(&Err(error), lasted);
        assert_eq!(of(Refused(error(401, None)).into(), short), Ended::Refused);
        assert_eq!(of(Refused(error(401, None)).into(), long), Ended::Refused);
        // A heartbeat with a token that ran out.
        assert_eq!(of(error(401, None).into(), short), Ended::Failed);
        assert_eq!(of(error(429, Some(9)).into(), short), Ended::Busy(Some(9)));
        assert_eq!(of(error(429, None).into(), long), Ended::Busy(None));
        assert_eq!(of(error(503, None).into(), short), Ended::Failed);
        assert_eq!(of(error(0, None).into(), long), Ended::Worked);
        assert_eq!(Ended::of(&Ok(Over::Closed), short), Ended::Worked);
    }

    #[test]
    fn the_spread_only_makes_a_wait_longer_and_by_a_fifth_at_most() {
        let wait = Duration::from_secs(100);
        for how in [Ended::Refused, Ended::Busy(None)] {
            for _ in 0..200 {
                let with = spread(wait, how);
                assert!(with >= wait && with <= Duration::from_secs(120), "{with:?}");
            }
        }
        assert_eq!(spread(wait, Ended::Failed), wait);
        assert_eq!(spread(wait, Ended::Worked), wait);
    }

    #[test]
    fn the_app_hears_at_once_of_a_removal_and_later_of_any_other_refusal() {
        assert_eq!(refused_as("DEVICE_REMOVED", 1), Some("removed"));
        assert_eq!(refused_as("UNAUTHENTICATED", 1), None);
        assert_eq!(refused_as("UNAUTHENTICATED", 2), None);
        assert_eq!(refused_as("UNAUTHENTICATED", 3), Some("unknown"));
        assert_eq!(refused_as("ERROR", 40), Some("unknown"));
    }
}
