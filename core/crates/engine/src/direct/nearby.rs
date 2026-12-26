//! Computers on the same network that let themselves be found (`contracts/direct.md`), with the
//! way printers are found (mDNS). What is said here is a claim by anybody on the network: it
//! gives nobody anything, and whoever is called still has to prove who it is.
use std::{
    collections::HashSet,
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4},
    sync::Arc,
    time::{Duration, Instant},
};

use mdns_sd::{DaemonEvent, DaemonStatus, IfKind, IfPredicate, Metrics, ServiceDaemon, ServiceInfo};
use simple_dns::{CLASS, Name, Packet, PacketFlag, QCLASS, QTYPE, Question, ResourceRecord, TYPE, rdata::RData};
use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::UdpSocket;
use uuid::Uuid;

use super::{address, prove};

const SERVICE: &str = "_remvanta._tcp.local";
const GROUP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 251), 5353);
/// Between two questions.
const ASK_EVERY: Duration = Duration::from_secs(4);
/// How long after its last answer a computer is still listed: three questions may get lost.
const KEPT: Duration = Duration::from_secs(15);
/// More computers than a network at home or in an office has.
const MOST: usize = 64;
/// More answers to one question than are read.
const MOST_ANSWERS: usize = 256;
/// More records than an answer about one computer has, and more computers than one answer names.
const MOST_RECORDS: usize = 128;
const MOST_NAMED: usize = 8;

/// More than this an answering program has no reason to remember. It keeps what others on the network send.
const MOST_KEPT: i64 = 20_000;

/// Whether computers are looked for on an interface, and shown there: the own network, no VPN as far as
/// its name tells. (`vpn_interface` knows fewer: it also decides which addresses may be called.)
fn local(name: &str, ip: IpAddr) -> bool {
    let lower = name.to_lowercase();
    let vpn = address::vpn_interface(name)
        || ["tap", "ppp", "zt", "ipsec", "nordlynx"].iter().any(|start| lower.starts_with(start))
        || ["vpn", "tap-windows", "wintun", "zerotier"].iter().any(|part| lower.contains(part));
    ip.is_ipv4() && !ip.is_loopback() && address::own_network(ip, false) && !vpn
}

/// What this computer tells the network about itself.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub device_id: Uuid,
    pub name: String,
    pub platform: String,
    pub port: u16,
}

impl Card {
    /// Named after the id: two computers with one name are not in each other's way.
    fn service(&self) -> mdns_sd::Result<ServiceInfo> {
        let id = self.device_id.to_string();
        let name = prove::clean(&self.name);
        let told = [("v", "1"), ("id", id.as_str()), ("name", name.as_str()), ("platform", self.platform.as_str())];
        let service = ServiceInfo::new(&format!("{SERVICE}."), &id, &format!("remvanta-{id}.local."), "", self.port, &told[..])?;
        Ok(service.enable_addr_auto())
    }
}

/// This computer can be found, for as long as this is kept.
pub struct Shown {
    pub card: Card,
    daemon: ServiceDaemon,
    name: String,
    alive: mdns_sd::Receiver<DaemonEvent>,
    /// How much it remembers: asked for at one look, read at the next.
    kept: Option<mdns_sd::Receiver<Metrics>>,
}

impl Shown {
    pub fn start(card: Card) -> mdns_sd::Result<Shown> {
        let service = card.service()?;
        let name = service.get_fullname().to_owned();
        let daemon = ServiceDaemon::new()?;
        let begin = || {
            daemon.disable_interface(IfKind::All)?;
            daemon.enable_interface(IfKind::Predicate(IfPredicate::new(|i| local(&i.name, i.ip()))))?;
            // It also starts with IPv6 alone, where nobody looks.
            if let Ok(DaemonStatus::Running(state)) = daemon.status()?.recv_timeout(Duration::from_millis(500))
                && !state.ipv4_socket().is_bound()
            {
                return Err(mdns_sd::Error::Msg(state.ipv4_socket().bind_error().unwrap_or("no socket for IPv4").to_owned()));
            }
            let alive = daemon.monitor()?;
            daemon.register(service)?;
            Ok(alive)
        };
        match begin() {
            Ok(alive) => Ok(Shown { card, daemon: daemon.clone(), name, alive, kept: None }),
            Err(error) => {
                let _ = daemon.shutdown();
                Err(error)
            }
        }
    }

    /// Whether it still answers, and has not been stuffed: it never forgets some of what anybody on the
    /// network sends, so then it is started again. Also empties what it reports, which nobody else reads.
    pub fn alive(&mut self) -> bool {
        while self.alive.try_recv().is_ok() {}
        let kept = self.kept.take().and_then(|kept| kept.try_recv().ok()).map_or(0, |kept| stuffed(&kept));
        self.kept = self.daemon.get_metrics().ok();
        !self.alive.is_disconnected() && kept <= MOST_KEPT
    }
}

impl Drop for Shown {
    /// Says goodbye, so that others that keep a list take it off at once.
    fn drop(&mut self) {
        let _ = self.daemon.unregister(&self.name);
        let _ = self.daemon.shutdown();
    }
}

fn stuffed(kept: &Metrics) -> i64 {
    kept.iter().filter(|(what, _)| what.starts_with("cached-") || *what == "timer").map(|(_, count)| *count).sum()
}

/// A computer that says it can be reached here.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Nearby {
    pub device_id: Uuid,
    pub name: String,
    pub platform: String,
    /// As a person would type it.
    pub address: String,
}

fn question(id: u16) -> Vec<u8> {
    let mut packet = Packet::new_query(id);
    packet.questions.push(Question::new(Name::new_unchecked(SERVICE), QTYPE::TYPE(TYPE::PTR), QCLASS::CLASS(CLASS::IN), false));
    packet.build_bytes_vec().unwrap_or_default()
}

/// The computers an answer names. `from`: who sent it. `id`: of the question it must belong to.
/// `own`: this computer's addresses. One that has no other is this computer: the app and the
/// service on one PC do not list each other.
fn answer(bytes: &[u8], from: IpAddr, id: Option<u16>, own: &HashSet<IpAddr>) -> Vec<Nearby> {
    let Ok(packet) = Packet::parse(bytes) else { return Vec::new() };
    if !packet.has_flags(PacketFlag::RESPONSE) || id.is_some_and(|id| packet.id() != id) {
        return Vec::new();
    }
    let records: Vec<_> = packet.answers.iter().chain(&packet.additional_records).collect();
    // Each name is looked for in all the others: a packet made to be slow is not read.
    if records.len() > MOST_RECORDS {
        return Vec::new();
    }
    let named = |r: &&&ResourceRecord| matches!(r.rdata, RData::PTR(_)) && r.name.to_string().eq_ignore_ascii_case(SERVICE);
    let mut found = Vec::new();
    for record in records.iter().filter(named).take(MOST_NAMED) {
        let RData::PTR(instance) = &record.rdata else { continue };
        let of = |name: &Name| *name == instance.0;
        let service = records.iter().find_map(|r| match &r.rdata {
            RData::SRV(srv) if of(&r.name) => Some(srv),
            _ => None,
        });
        let told = records.iter().find_map(|r| match &r.rdata {
            RData::TXT(txt) if of(&r.name) => Some(txt),
            _ => None,
        });
        let (Some(service), Some(told)) = (service, told) else { continue };
        let word = |key: &str| {
            let raw = told.iter_raw().find(|(k, _)| k.eq_ignore_ascii_case(key.as_bytes())).and_then(|(_, value)| value);
            String::from_utf8_lossy(raw.unwrap_or_default()).into_owned()
        };
        let Ok(device_id) = Uuid::parse_str(&word("id")) else { continue };
        let ips: Vec<IpAddr> = records
            .iter()
            .filter(|r| r.name == service.target)
            .filter_map(|r| if let RData::A(a) = &r.rdata { Some(IpAddr::V4(a.address.into())) } else { None })
            .filter(|ip| !ip.is_loopback() && address::own_network(*ip, false) && !own.contains(ip))
            .collect();
        // Where the answer came from is reachable for sure. Another address stands when a router
        // passed the answer on for the computer.
        let Some(ip) = ips.iter().find(|ip| **ip == from).or(ips.first()) else { continue };
        if service.port == 0 {
            continue;
        }
        found.push(Nearby {
            device_id,
            name: prove::clean(&word("name")),
            platform: prove::platform(&word("platform")),
            address: if service.port == address::PORT { ip.to_string() } else { format!("{ip}:{}", service.port) },
        });
    }
    found
}

/// The computers that answered lately.
#[derive(Default)]
pub struct List(Vec<(Nearby, Instant)>);

impl List {
    pub fn heard(&mut self, one: Nearby, now: Instant) {
        self.forget(now);
        let room = self.0.len() < MOST;
        match self.0.iter_mut().find(|(n, _)| n.device_id == one.device_id && n.address == one.address) {
            Some(kept) => *kept = (one, now),
            None if room => self.0.push((one, now)),
            None => {}
        }
    }

    pub fn forget(&mut self, now: Instant) {
        self.0.retain(|(_, heard)| now.saturating_duration_since(*heard) < KEPT);
    }

    /// Each once, the one heard first: who comes later with the same id does not take its place.
    pub fn each(&self) -> Vec<Nearby> {
        let mut seen = HashSet::new();
        self.0.iter().filter(|(n, _)| seen.insert(n.device_id)).map(|(n, _)| n.clone()).collect()
    }

    /// Where a computer says it is.
    pub fn addresses(&self, device_id: Uuid) -> Vec<String> {
        self.0.iter().filter(|(n, _)| n.device_id == device_id).map(|(n, _)| n.address.clone()).collect()
    }
}

/// What came of looking.
pub enum Seen {
    Computer(Nearby),
    /// One question is over. Empty, or why nobody can be found: `no_network`, or `not_allowed`
    /// (macOS keeps this program from the local network).
    Asked(&'static str),
}

/// Asks from a port of its own, and the answers come straight back to it. Listening on 5353 in
/// place of that would make Windows ask the person whether others may reach this program.
fn asking(own: Ipv4Addr) -> io::Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_multicast_if_v4(&own)?;
    socket.set_nonblocking(true)?;
    socket.bind(&SocketAddr::from((own, 0)).into())?;
    UdpSocket::from_std(socket.into())
}

/// Linux's usual firewall (`ufw`) drops such an answer, but lets in what is sent to the group.
/// Bound to the group's address, so that this gets nothing meant for the system's own program.
#[cfg(target_os = "linux")]
fn listening(own: Ipv4Addr) -> io::Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    socket.set_multicast_if_v4(&own)?;
    socket.set_multicast_ttl_v4(255)?;
    socket.set_nonblocking(true)?;
    socket.bind(&GROUP.into())?;
    socket.join_multicast_v4(GROUP.ip(), &own)?;
    UdpSocket::from_std(socket.into())
}

/// One question on one socket, and its answers until the next one.
async fn ask(socket: UdpSocket, id: Option<u16>, own: Arc<HashSet<IpAddr>>, tell: Arc<dyn Fn(Seen) + Send + Sync>) -> io::Result<()> {
    socket.send_to(&question(id.unwrap_or(0)), GROUP).await?;
    let hear = async {
        let mut bytes = vec![0; 9000];
        for _ in 0..MOST_ANSWERS {
            let Ok((length, from)) = socket.recv_from(&mut bytes).await else {
                // Windows tells here of an earlier packet that nobody took.
                tokio::time::sleep(Duration::from_millis(20)).await;
                continue;
            };
            if from.port() != GROUP.port() || !address::own_network(from.ip(), false) {
                continue;
            }
            answer(&bytes[..length], from.ip(), id, &own).into_iter().for_each(|one| tell(Seen::Computer(one)));
        }
    };
    let _ = tokio::time::timeout(ASK_EVERY, hear).await;
    Ok(())
}

/// Looks for computers until it is stopped.
pub async fn look(tell: Arc<dyn Fn(Seen) + Send + Sync>) {
    loop {
        let all = if_addrs::get_if_addrs().unwrap_or_default();
        let own: Arc<HashSet<IpAddr>> = Arc::new(all.iter().map(|i| i.ip()).collect());
        let mut asked = tokio::task::JoinSet::new();
        // Windows gives a number also to a card without a cable.
        for i in all.iter().filter(|i| local(&i.name, i.ip()) && (!i.is_link_local() || i.is_oper_up())) {
            let IpAddr::V4(ip) = i.ip() else { continue };
            let id = remvanta_protocol::random().map(u16::from_be_bytes).unwrap_or(1);
            match asking(ip) {
                Ok(socket) => drop(asked.spawn(ask(socket, Some(id), own.clone(), tell.clone()))),
                Err(error) => drop(asked.spawn(async move { Err(error) })),
            }
            #[cfg(target_os = "linux")]
            if let Ok(socket) = listening(ip) {
                asked.spawn(ask(socket, None, own.clone(), tell.clone()));
            }
        }
        let next = tokio::time::Instant::now() + ASK_EVERY;
        let (mut worked, mut refused) = (false, false);
        while let Some(result) = asked.join_next().await {
            match result {
                Ok(Ok(())) => worked = true,
                Ok(Err(error)) => refused |= matches!(error.kind(), io::ErrorKind::HostUnreachable | io::ErrorKind::PermissionDenied),
                Err(_) => {}
            }
        }
        tell(Seen::Asked(match (worked, refused) {
            (true, _) => "",
            (false, true) if cfg!(target_os = "macos") => "not_allowed",
            _ => "no_network",
        }));
        tokio::time::sleep_until(next).await;
    }
}

#[cfg(test)]
mod tests {
    use simple_dns::rdata::{A, PTR, SRV, TXT};

    use super::*;

    const ID: &str = "0a55ae44-9c1f-4a55-8b6c-3f1f6a1c2d3e";

    struct Said<'a> {
        id: &'a str,
        name: &'a str,
        platform: &'a str,
        port: u16,
        ips: &'a [Ipv4Addr],
    }

    const OFFICE: Said = Said { id: ID, name: "Office PC", platform: "windows", port: 47820, ips: &[Ipv4Addr::new(192, 168, 1, 20)] };

    fn packet(said: &Said, change: impl FnOnce(&mut Packet)) -> Vec<u8> {
        let (instance, host) = (format!("one.{SERVICE}"), "one.local".to_owned());
        let record = |name: &str, rdata| ResourceRecord::new(Name::new(name).unwrap().into_owned(), CLASS::IN, 10, rdata);
        let mut packet = Packet::new_reply(7);
        packet.answers.push(record(SERVICE, RData::PTR(PTR(Name::new(&instance).unwrap()))));
        let target = Name::new(&host).unwrap();
        packet.additional_records.push(record(&instance, RData::SRV(SRV { priority: 0, weight: 0, port: said.port, target })));
        let mut txt = TXT::new();
        for (key, value) in [("id", said.id), ("name", said.name), ("platform", said.platform)] {
            txt.add_attribute(key, Some(value.as_bytes())).unwrap();
        }
        packet.additional_records.push(record(&instance, RData::TXT(txt)));
        for ip in said.ips {
            packet.additional_records.push(record(&host, RData::A(A { address: (*ip).into() })));
        }
        change(&mut packet);
        packet.build_bytes_vec().unwrap()
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn read_by(said: &Said, from: &str, own: &[&str]) -> Vec<Nearby> {
        answer(&packet(said, |_| ()), ip(from), Some(7), &own.iter().map(|text| ip(text)).collect())
    }

    #[test]
    fn this_computer_is_not_found_by_itself() {
        // Windows gives its own answer back with another sender than the network's address.
        for from in ["192.168.1.20", "127.0.0.1"] {
            assert!(read_by(&OFFICE, from, &["192.168.1.20", "127.0.0.1"]).is_empty(), "{from}");
        }
        // Two computers with Docker have one address in common.
        let two = [Ipv4Addr::new(172, 17, 0, 1), Ipv4Addr::new(192, 168, 1, 20)];
        let found = read_by(&Said { ips: &two, ..OFFICE }, "192.168.1.20", &["192.168.1.5", "172.17.0.1"]);
        assert_eq!(found[0].address, "192.168.1.20");
    }

    fn read(said: &Said, from: &str) -> Vec<Nearby> {
        read_by(said, from, &[])
    }

    #[test]
    fn a_computer_that_answers_is_read() {
        let found = read(&OFFICE, "192.168.1.20");
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].name.as_str(), found[0].platform.as_str()), ("Office PC", "windows"));
        assert_eq!((found[0].device_id.to_string().as_str(), found[0].address.as_str()), (ID, "192.168.1.20"));
        assert_eq!(read(&Said { port: 5000, ..OFFICE }, "192.168.1.20")[0].address, "192.168.1.20:5000");
        assert!(address::parse(&read(&Said { port: 5000, ..OFFICE }, "192.168.1.20")[0].address).is_some());
    }

    #[test]
    fn the_address_that_answered_is_used_and_only_the_own_network() {
        let two = [Ipv4Addr::new(172, 17, 0, 1), Ipv4Addr::new(192, 168, 1, 20)];
        assert_eq!(read(&Said { ips: &two, ..OFFICE }, "192.168.1.20")[0].address, "192.168.1.20");
        // Passed on by a router.
        assert_eq!(read(&OFFICE, "192.168.1.1")[0].address, "192.168.1.20");
        for bad in [Ipv4Addr::new(8, 8, 8, 8), Ipv4Addr::LOCALHOST, Ipv4Addr::UNSPECIFIED, Ipv4Addr::new(100, 80, 1, 4)] {
            assert!(read(&Said { ips: &[bad], ..OFFICE }, "192.168.1.20").is_empty(), "{bad}");
        }
        assert!(read(&Said { ips: &[], ..OFFICE }, "192.168.1.20").is_empty());
    }

    #[test]
    fn a_misleading_or_damaged_answer_does_no_harm() {
        let from = "192.168.1.20";
        assert_eq!(read(&Said { name: "Of\u{202e}fice\nPC\u{7}", ..OFFICE }, from)[0].name, "OfficePC");
        assert_eq!(read(&Said { name: "", ..OFFICE }, from)[0].name, "Computer");
        assert!(read(&Said { name: &"x".repeat(200), ..OFFICE }, from)[0].name.len() <= 64);
        assert_eq!(read(&Said { platform: "<b>", ..OFFICE }, from)[0].platform, "");
        assert!(read(&Said { id: "not an id", ..OFFICE }, from).is_empty());
        assert!(read(&Said { port: 0, ..OFFICE }, from).is_empty());
        let good = packet(&OFFICE, |_| ());
        assert!(answer(&good, ip(from), Some(8), &HashSet::new()).is_empty(), "another question's answer");
        assert!(answer(&question(7), ip(from), Some(7), &HashSet::new()).is_empty(), "a question is no answer");
        for end in 0..good.len() {
            let _ = answer(&good[..end], ip(from), Some(7), &HashSet::new());
        }
        for at in 0..good.len() {
            for value in [0, 0xc0, 0xff] {
                let mut bad = good.clone();
                bad[at] = value;
                let _ = answer(&bad, ip(from), Some(7), &HashSet::new());
            }
        }
        let more = |count| packet(&OFFICE, |p| p.answers.extend(std::iter::repeat_n(p.answers[0].clone(), count)));
        assert!(answer(&more(500), ip(from), Some(7), &HashSet::new()).is_empty(), "too much to be one answer");
        let many = more(100);
        assert!(answer(&many, ip(from), Some(7), &HashSet::new()).len() <= MOST_NAMED);
    }

    fn at(id: Uuid, address: &str) -> Nearby {
        Nearby { device_id: id, name: "PC".into(), platform: String::new(), address: address.into() }
    }

    #[test]
    fn each_computer_is_listed_once_and_forgotten_when_it_is_silent() {
        let (mut list, start, id) = (List::default(), Instant::now(), Uuid::new_v4());
        list.heard(at(id, "192.168.1.20"), start);
        list.heard(at(id, "192.168.1.21"), start);
        assert_eq!(list.each(), [at(id, "192.168.1.20")]);
        assert_eq!(list.addresses(id), ["192.168.1.20", "192.168.1.21"]);
        list.heard(at(id, "192.168.1.21"), start + KEPT / 2);
        list.forget(start + KEPT);
        assert_eq!(list.each(), [at(id, "192.168.1.21")]);
        list.forget(start + KEPT * 2);
        assert!(list.each().is_empty());
        for _ in 0..500 {
            list.heard(at(Uuid::new_v4(), "192.168.1.66"), start);
        }
        assert_eq!(list.each().len(), MOST);
    }

    #[test]
    fn what_is_told_can_be_said() {
        let card = Card { device_id: Uuid::new_v4(), name: "ü".repeat(200), platform: "macos".into(), port: 47820 };
        let service = card.service().unwrap();
        assert_eq!(service.get_property_val_str("id"), Some(card.device_id.to_string().as_str()));
        assert!(!service.get_fullname().contains('ü'));
    }

    #[test]
    fn what_an_answering_program_remembers_is_counted() {
        let kept = |list: &[(&str, i64)]| stuffed(&list.iter().map(|(what, count)| ((*what).to_owned(), *count)).collect());
        assert_eq!(kept(&[("cached-srv", 5), ("cached-nsec", 7), ("timer", 3), ("respond", 90_000)]), 15);
    }

    #[test]
    fn only_the_own_network_is_asked() {
        assert!(local("en0", ip("192.168.1.5")) && local("Ethernet", ip("10.0.0.5")));
        for (name, other) in [
            ("utun3", "10.8.0.2"),
            ("tailscale0", "100.80.1.4"),
            ("OpenVPN TAP-Windows6", "10.8.0.2"),
            ("NordLynx", "10.5.0.2"),
            ("tap0", "10.8.0.2"),
            ("ztabcdef", "10.147.17.5"),
            ("lo", "127.0.0.1"),
            ("eth0", "8.8.8.8"),
            ("en0", "fe80::1"),
        ] {
            assert!(!local(name, ip(other)), "{name}");
        }
    }
}
