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

use simple_dns::{
    CLASS, Name, Packet, PacketFlag, QCLASS, QTYPE, Question, ResourceRecord, TYPE,
    rdata::{A, PTR, RData, SRV, TXT},
};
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

/// Questions read in a second, and answers given: more is nobody looking for a computer.
const MOST_READ: u32 = 300;
const MOST_GIVEN: u32 = 30;
/// Longer than any packet meant here. Names in one can point to each other, so that reading a long
/// one made for it takes long: it is not read.
const LONGEST: usize = 1500;
/// Between two looks at the networks this computer is in.
const LOOK_AGAIN: Duration = Duration::from_secs(5);
/// The group is joined anew after this in any case.
const JOIN_AGAIN: Duration = Duration::from_secs(60);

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
    /// The answer to a question for computers. `here`: where the asking one reaches this one, the likeliest first. `asked`: a question of the old kind, from a port of its own, wants its id and itself back.
    fn answer(&self, here: &[Ipv4Addr], asked: Option<(u16, &Question)>) -> simple_dns::Result<Vec<u8>> {
        // Named after the id: two computers with one name are not in each other's way.
        let id = self.device_id.to_string();
        let (instance, host) = (format!("{id}.{SERVICE}"), format!("remvanta-{id}.local"));
        let (service, instance, host) = (Name::new_unchecked(SERVICE), Name::new(&instance)?, Name::new(&host)?);
        let mut told = TXT::new();
        for (key, value) in [("v", "1"), ("id", &id), ("name", &prove::clean(&self.name)), ("platform", &self.platform)] {
            told.add_attribute(key, Some(value.as_bytes()))?;
        }
        let mut packet = Packet::new_reply(asked.map_or(0, |(id, _)| id));
        packet.set_flags(PacketFlag::AUTHORITATIVE_ANSWER);
        packet.questions.extend(asked.map(|(_, question)| question.clone()));
        let record = |name: &Name<'_>, data| ResourceRecord::new(name.clone().into_owned(), CLASS::IN, 10, data);
        packet.answers.push(record(&service, RData::PTR(PTR(instance.clone()))));
        packet
            .additional_records
            .push(record(&instance, RData::SRV(SRV { priority: 0, weight: 0, port: self.port, target: host.clone() })));
        packet.additional_records.push(record(&instance, RData::TXT(told)));
        packet.additional_records.extend(here.iter().take(MOST_NAMED).map(|ip| record(&host, RData::A(A { address: (*ip).into() }))));
        packet.build_bytes_vec()
    }
}

/// The question in a packet that is for computers like this one.
fn asked_for<'a>(packet: &'a Packet<'a>) -> Option<&'a Question<'a>> {
    let kind = |q: &Question| matches!(q.qtype, QTYPE::TYPE(TYPE::PTR) | QTYPE::ANY);
    packet.questions.iter().take(MOST_NAMED).find(|q| kind(q) && q.qname.to_string().eq_ignore_ascii_case(SERVICE))
}

/// One of this computer's addresses in a network where it is shown.
#[derive(Debug, Clone, PartialEq)]
struct Net {
    ip: Ipv4Addr,
    mask: Ipv4Addr,
    /// Another number: the interface went and came back.
    index: Option<u32>,
}

impl Net {
    fn holds(&self, ip: Ipv4Addr) -> bool {
        let mask = u32::from(self.mask);
        mask != 0 && u32::from(self.ip) & mask == u32::from(ip) & mask
    }
}

fn nets() -> Vec<Net> {
    let all = if_addrs::get_if_addrs().unwrap_or_default();
    // Windows gives a number also to a card without a cable.
    let shown = all.iter().filter(|i| local(&i.name, i.ip()) && (!i.is_link_local() || i.is_oper_up()));
    shown
        .filter_map(
            |i| if let if_addrs::IfAddr::V4(v4) = &i.addr { Some(Net { ip: v4.ip, mask: v4.netmask, index: i.index }) } else { None },
        )
        .collect()
}

/// The networks an address is in, the narrowest first: Docker, for one, can take a range the home network lies in.
fn around(nets: &[Net], ip: Ipv4Addr) -> Vec<usize> {
    let mut found: Vec<usize> = (0..nets.len()).filter(|at| nets[*at].holds(ip)).collect();
    found.sort_by_key(|at| std::cmp::Reverse(u32::from(nets[*at].mask)));
    found
}

/// A socket that hears what is asked in these networks, next to the system's own program on that port.
/// `missed` is told each network that could not be joined.
fn hearing(nets: &[Net], mut missed: impl FnMut(&Net, &io::Error)) -> io::Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    #[cfg(target_os = "macos")]
    socket.set_reuse_port(true)?;
    socket.set_multicast_ttl_v4(255)?;
    socket.set_nonblocking(true)?;
    // Linux can take only what is for the group, and nothing that is meant for the system's program.
    let at = if cfg!(target_os = "linux") { GROUP } else { SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, GROUP.port()) };
    socket.bind(&at.into())?;
    let mut joined = Err(io::Error::from(io::ErrorKind::NetworkUnreachable));
    for net in nets {
        match socket.join_multicast_v4(GROUP.ip(), &net.ip) {
            Ok(()) => joined = Ok(()),
            // Two addresses of one interface: the second is joined already.
            Err(error) if error.kind() == io::ErrorKind::AddrInUse => {}
            Err(error) => missed(net, &error),
        }
    }
    joined?;
    UdpSocket::from_std(socket.into())
}

/// This computer can be found, for as long as this is kept. It remembers nothing of what others send.
pub struct Shown {
    pub card: Card,
    task: tokio::task::JoinHandle<()>,
}

impl Shown {
    pub fn start(card: Card) -> Shown {
        Shown { task: tokio::spawn(show(card.clone())), card }
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn show(card: Card) {
    let mut failed = false;
    let mut said = HashSet::new();
    loop {
        let nets = nets();
        let missed = |net: &Net, error: &io::Error| {
            if said.len() < MOST && said.insert(net.ip) {
                log!("direct: others cannot find this computer at {}: {error}", net.ip);
            }
        };
        match hearing(&nets, missed) {
            Ok(socket) => {
                failed = false;
                let since = Instant::now();
                let changed = async {
                    loop {
                        tokio::time::sleep(LOOK_AGAIN).await;
                        if since.elapsed() > JOIN_AGAIN || self::nets() != nets {
                            break;
                        }
                    }
                };
                tokio::select! {
                    () = changed => {}
                    () = reply(&socket, &card, &nets) => {}
                }
            }
            Err(error) => {
                // Without a network there is nobody to be found by. Said once.
                if !failed && !nets.is_empty() {
                    failed = true;
                    log!("direct: others cannot find this computer: {error}");
                }
                tokio::time::sleep(LOOK_AGAIN).await;
            }
        }
    }
}

/// Answers questions for computers, in a second at most as many as somebody could mean.
async fn reply(socket: &UdpSocket, card: &Card, nets: &[Net]) {
    let mut bytes = vec![0; 9000];
    let (mut second, mut read, mut given) = (Instant::now(), 0, 0);
    // Everybody in a network hears an answer to the group, so one a second is enough there.
    let mut told = vec![false; nets.len()];
    loop {
        let heard = socket.recv_from(&mut bytes).await;
        if second.elapsed() >= Duration::from_secs(1) {
            (second, read, given) = (Instant::now(), 0, 0);
            told.fill(false);
        }
        read += 1;
        if read > MOST_READ {
            // The rest of this second is left to the system, which drops what does not fit.
            tokio::time::sleep(Duration::from_secs(1).saturating_sub(second.elapsed())).await;
        }
        let Ok((length, SocketAddr::V4(from))) = heard else {
            // Windows tells here of an earlier answer that nobody took.
            tokio::time::sleep(Duration::from_millis(20)).await;
            continue;
        };
        // Only a neighbour is answered. The first bit of the third byte: an answer, no question.
        let near = around(nets, *from.ip());
        if near.is_empty() || given >= MOST_GIVEN || !(12..=LONGEST).contains(&length) || bytes[2] & 0x80 != 0 {
            continue;
        }
        let Ok(packet) = Packet::parse(&bytes[..length]) else { continue };
        let Some(question) = asked_for(&packet) else { continue };
        given += 1;
        if from.port() != GROUP.port() {
            let here: Vec<Ipv4Addr> = near.iter().map(|at| nets[*at].ip).collect();
            if let Ok(answer) = card.answer(&here, Some((packet.id(), question))) {
                let _ = socket.send_to(&answer, from).await;
            }
            continue;
        }
        for at in near {
            let ip = nets[at].ip;
            if !std::mem::replace(&mut told[at], true)
                && socket2::SockRef::from(socket).set_multicast_if_v4(&ip).is_ok()
                && let Ok(answer) = card.answer(&[ip], None)
            {
                let _ = socket.send_to(&answer, GROUP).await;
            }
        }
    }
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
    if bytes.len() > LONGEST {
        return Vec::new();
    }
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
#[cfg(target_os = "linux")]
fn listening(net: &Net) -> io::Result<UdpSocket> {
    let socket = hearing(std::slice::from_ref(net), |_, _| ())?;
    socket2::SockRef::from(&socket).set_multicast_if_v4(&net.ip)?;
    Ok(socket)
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
        for net in nets() {
            let id = remvanta_protocol::random().map(u16::from_be_bytes).unwrap_or(1);
            match asking(net.ip) {
                Ok(socket) => drop(asked.spawn(ask(socket, Some(id), own.clone(), tell.clone()))),
                Err(error) => drop(asked.spawn(async move { Err(error) })),
            }
            #[cfg(target_os = "linux")]
            if let Ok(socket) = listening(&net) {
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
        let many = more(20);
        assert!(many.len() <= LONGEST);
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
    fn what_this_computer_says_is_what_the_other_one_reads() {
        let card = Card { device_id: Uuid::new_v4(), name: "Büro \u{202e}PC".into(), platform: "macos".into(), port: 5000 };
        let here = Ipv4Addr::new(192, 168, 1, 20);
        let asked = question(77);
        let packet = Packet::parse(&asked).unwrap();
        let said = card.answer(&[here], Some((packet.id(), asked_for(&packet).unwrap()))).unwrap();
        let read = answer(&said, here.into(), Some(77), &HashSet::new());
        let wanted =
            Nearby { device_id: card.device_id, name: "Büro PC".into(), platform: "macos".into(), address: "192.168.1.20:5000".into() };
        assert_eq!(read, answer(&card.answer(&[here], None).unwrap(), here.into(), None, &HashSet::new()));
        assert_eq!(read, [wanted]);
        let long = Card { name: "ü".repeat(500), ..card };
        assert!(long.answer(&[here], None).unwrap().len() < 1200, "one packet");
    }

    #[test]
    fn only_a_question_for_such_computers_is_answered() {
        let ask = |name: &'static str, kind| {
            let mut packet = Packet::new_query(1);
            packet.questions.push(Question::new(Name::new_unchecked(name), kind, QCLASS::CLASS(CLASS::IN), false));
            packet.build_bytes_vec().unwrap()
        };
        let is = |bytes: &[u8]| asked_for(&Packet::parse(bytes).unwrap()).is_some();
        assert!(is(&ask("_remvanta._tcp.local", QTYPE::TYPE(TYPE::PTR))) && is(&ask("_Remvanta._TCP.local", QTYPE::ANY)));
        assert!(!is(&ask("_ipp._tcp.local", QTYPE::TYPE(TYPE::PTR))) && !is(&ask("_remvanta._tcp.local", QTYPE::TYPE(TYPE::A))));
    }

    #[test]
    fn a_neighbour_is_told_the_address_in_its_own_network() {
        let net = |ip: [u8; 4], mask: [u8; 4]| Net { ip: ip.into(), mask: mask.into(), index: None };
        let home = net([192, 168, 1, 20], [255, 255, 255, 0]);
        assert!(home.holds(Ipv4Addr::new(192, 168, 1, 99)));
        assert!(!home.holds(Ipv4Addr::new(192, 168, 2, 99)) && !home.holds(Ipv4Addr::new(8, 8, 8, 8)));
        assert!(!net([192, 168, 1, 20], [0; 4]).holds(Ipv4Addr::new(8, 8, 8, 8)));
        // Docker's range around the home network, listed first: the narrower one is the likelier.
        let both = [net([192, 168, 0, 1], [255, 255, 240, 0]), home];
        assert_eq!(around(&both, Ipv4Addr::new(192, 168, 1, 99)), [1, 0]);
        assert!(around(&both, Ipv4Addr::new(10, 0, 0, 1)).is_empty());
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
