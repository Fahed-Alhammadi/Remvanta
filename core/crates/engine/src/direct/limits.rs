//! How often a wrong password may be tried, and how many callers may stand at the door.
//! The time is given in, so nothing here looks at a clock.
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv6Addr},
    sync::{Arc, Mutex},
};

use serde::{Deserialize, Serialize};

const QUARTER: u64 = 15 * 60;
const HOUR: u64 = 60 * 60;
const WRONG_FROM_ONE: usize = 5;
const WRONG_FROM_ALL: usize = 30;
const PLACES: usize = 8;
const PLACES_FROM_ONE: usize = 2;
const PLACES_KEPT: usize = 4;

/// An IPv6 network is one address here: a computer in it can take any number of them. Not the
/// link-local ones, which all computers without a router share.
fn counted(ip: IpAddr) -> IpAddr {
    match super::address::plain(ip) {
        IpAddr::V6(v6) if v6.segments()[0] & 0xffc0 != 0xfe80 => {
            let s = v6.segments();
            IpAddr::V6(Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
        }
        whole => whole,
    }
}

/// The wrong passwords of the last hour. Kept across a restart.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Limits {
    wrong: Vec<(IpAddr, u64)>,
}

impl Limits {
    /// Whether a password may be tried from this address now, or how many seconds to wait.
    pub fn may_try(&mut self, from: IpAddr, now: u64) -> Result<(), u64> {
        let from = counted(from);
        // A clock that was set back must not make an old attempt last longer than it would.
        self.wrong.iter_mut().for_each(|(_, at)| *at = (*at).min(now));
        self.wrong.retain(|(_, at)| now - at < HOUR);
        if self.wrong.len() >= WRONG_FROM_ALL {
            let last = self.wrong.iter().map(|(_, at)| *at).max().unwrap_or(0);
            if now < last + QUARTER {
                return Err(last + QUARTER - now);
            }
        }
        let mut here: Vec<u64> = self.wrong.iter().filter(|(ip, at)| *ip == from && now - at < QUARTER).map(|(_, at)| *at).collect();
        here.sort_unstable();
        match here.len().checked_sub(WRONG_FROM_ONE) {
            Some(oldest) => Err(here[oldest] + QUARTER - now),
            None => Ok(()),
        }
    }

    /// An attempt began. It counts as wrong until `right` says otherwise.
    pub fn began(&mut self, from: IpAddr, now: u64) {
        self.wrong.push((counted(from), now));
    }

    /// The attempt that began last from this address had the right password.
    pub fn right(&mut self, from: IpAddr) {
        let from = counted(from);
        if let Some(at) = self.wrong.iter().rposition(|(ip, _)| *ip == from) {
            self.wrong.remove(at);
        }
    }
}

#[derive(Debug, Default)]
struct Taken {
    open: HashMap<IpAddr, usize>,
    kept: HashMap<IpAddr, usize>,
}

/// The places for callers that have not proved who they are.
#[derive(Debug, Default, Clone)]
pub struct Places(Arc<Mutex<Taken>>);

/// One place, given back when it is dropped.
#[derive(Debug)]
pub struct Place {
    taken: Arc<Mutex<Taken>>,
    from: IpAddr,
    kept: bool,
}

impl Places {
    /// `known`: a computer that may connect used this address before.
    pub fn take(&self, from: IpAddr, known: bool) -> Option<Place> {
        let from = counted(from);
        let mut taken = self.0.lock().expect("places");
        let free = |of: &HashMap<IpAddr, usize>, all: usize| {
            of.values().sum::<usize>() < all && of.get(&from).copied().unwrap_or(0) < PLACES_FROM_ONE
        };
        let kept = if free(&taken.open, PLACES) {
            false
        } else if known && free(&taken.kept, PLACES_KEPT) {
            true
        } else {
            return None;
        };
        *if kept { &mut taken.kept } else { &mut taken.open }.entry(from).or_default() += 1;
        Some(Place { taken: self.0.clone(), from, kept })
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut taken = self.taken.lock().expect("places");
        let of = if self.kept { &mut taken.kept } else { &mut taken.open };
        if let Some(count) = of.get_mut(&self.from) {
            *count -= 1;
            if *count == 0 {
                of.remove(&self.from);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;

    use super::*;

    const START: u64 = 1_800_000_000;

    fn from(last: u8) -> IpAddr {
        IpAddr::from([192, 168, 1, last])
    }

    #[test]
    fn five_wrong_from_one_address_and_then_it_waits() {
        let mut limits = Limits::default();
        for n in 0..5 {
            assert_eq!(limits.may_try(from(1), START + n), Ok(()));
            limits.began(from(1), START + n);
        }
        assert_eq!(limits.may_try(from(1), START + 10), Err(890), "until 15 minutes after the first");
        assert_eq!(limits.may_try(from(2), START + 10), Ok(()), "another address is not held up");
        assert_eq!(limits.may_try(from(1), START + 900), Ok(()));
    }

    #[test]
    fn thirty_wrong_from_anywhere_and_passwords_rest() {
        let mut limits = Limits::default();
        for n in 0..30u8 {
            limits.began(from(n), START + u64::from(n));
        }
        assert_eq!(limits.may_try(from(200), START + 30), Err(899), "15 minutes after the last");
        assert_eq!(limits.may_try(from(200), START + 29 + 900), Ok(()));
    }

    #[test]
    fn a_right_password_is_not_counted() {
        let mut limits = Limits::default();
        for n in 0..20 {
            assert_eq!(limits.may_try(from(1), START + n), Ok(()));
            limits.began(from(1), START + n);
            limits.right(from(1));
        }
    }

    #[test]
    fn a_restart_forgets_nothing() {
        let mut limits = Limits::default();
        (0..5).for_each(|n| limits.began(from(1), START + n));
        let text = serde_json::to_string(&limits).unwrap();
        let mut again: Limits = serde_json::from_str(&text).unwrap();
        assert!(again.may_try(from(1), START + 10).is_err());
    }

    #[test]
    fn a_clock_that_was_set_back_does_not_lock_the_door_for_long() {
        let mut limits = Limits::default();
        (0..5).for_each(|n| limits.began(from(1), START + n));
        assert!(limits.may_try(from(1), START - 100_000).is_err_and(|wait| wait <= 900));
    }

    #[test]
    fn an_ipv6_network_counts_as_one_address() {
        let mut limits = Limits::default();
        for n in 1..=5 {
            limits.began(format!("fd00::{n}").parse().unwrap(), START);
        }
        assert!(limits.may_try("fd00::99".parse().unwrap(), START).is_err());
        assert!(limits.may_try("fd00:0:0:1::1".parse().unwrap(), START).is_ok());
    }

    #[test]
    fn neighbours_without_a_router_are_told_apart() {
        let mut limits = Limits::default();
        (0..5).for_each(|_| limits.began("fe80::1".parse().unwrap(), START));
        assert!(limits.may_try("fe80::1".parse().unwrap(), START).is_err());
        assert!(limits.may_try("fe80::2".parse().unwrap(), START).is_ok());
    }

    #[test]
    fn eight_may_stand_at_the_door_two_from_one_address() {
        let places = Places::default();
        let mut held = vec![places.take(from(1), false).unwrap(), places.take(from(1), false).unwrap()];
        assert!(places.take(from(1), false).is_none(), "a third from one address");
        held.extend((2..8).map(|n| places.take(from(n), false).unwrap()));
        assert!(places.take(from(9), false).is_none(), "a ninth");
        drop(held.pop());
        assert!(places.take(from(9), false).is_some(), "a place that was given back");
    }

    #[test]
    fn a_known_address_finds_a_place_when_the_door_is_full() {
        let places = Places::default();
        let _held: Vec<_> = (1..9).map(|n| places.take(from(n), false).unwrap()).collect();
        let known: Vec<_> = (20..24).map(|n| places.take(from(n), true).unwrap()).collect();
        assert_eq!(known.len(), 4);
        assert!(places.take(from(30), true).is_none());
    }
}
