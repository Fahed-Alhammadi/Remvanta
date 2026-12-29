//! The keys and frames of a session's tunnel, the path through the server that the server
//! cannot read. See "The tunnel" in `docs/security/peer-binding.md`. The page has its own
//! writing of the same rules (`apps/console/src/viewer/tunnel-crypto.ts`), and both are held to
//! `contracts/vectors/tunnel.json`. Nothing here touches the network.

use aes_gcm::{AeadInOut, Aes256Gcm, KeyInit};
use p256::{
    PublicKey, SecretKey,
    ecdh::{SharedSecret, diffie_hellman},
    elliptic_curve::{Generate, sec1::ToSec1Point},
};
use sha2::Sha256;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{
    Error, Grant, NONCE_SIZE, PUBLIC_KEY_SIZE, Role, capability_hash, decode, parse_public_key, sha256, signed_fields, verify_signature,
    wire,
};

pub const LABEL_TUNNEL_BINDING: &str = "remvanta/tunnel-binding/v1";
const INFO_HOST: &[u8] = b"remvanta/tunnel/v1 host";
const INFO_CONTROLLER: &[u8] = b"remvanta/tunnel/v1 controller";

/// The most content one frame carries.
pub const MAX_CONTENT: usize = 32_768;
/// The kind and the counter in front of the sealed data.
const HEADER_SIZE: usize = 9;
const TAG_SIZE: usize = 16;
/// The last counter that is used: the largest whole number the page can count to.
const LAST_COUNTER: u64 = (1 << 53) - 1;

/// This side's key for one tunnel. The private half cannot be read, and is used up by
/// `TunnelCheck::keys`.
pub struct TunnelKey {
    private: SecretKey,
    public: [u8; PUBLIC_KEY_SIZE],
}

impl TunnelKey {
    pub fn generate() -> Result<Self, Error> {
        SecretKey::try_generate().map(Self::from_private).map_err(|_| Error::Random)
    }

    fn from_private(private: SecretKey) -> Self {
        let point = private.public_key().to_sec1_point(false);
        let public = point.as_bytes().try_into().expect("an uncompressed point has 65 bytes");
        TunnelKey { private, public }
    }

    /// The 65-byte uncompressed public point.
    pub fn public_key(&self) -> &[u8; PUBLIC_KEY_SIZE] {
        &self.public
    }

    fn exchange(self, peer: &PublicKey) -> SharedSecret {
        // This is a copy, which nothing else wipes.
        let scalar = Zeroizing::new(self.private.to_nonzero_scalar());
        diffie_hellman(&*scalar, peer.as_affine())
    }
}

/// What one end signs to tie its key for a tunnel to the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunnelBinding<'a> {
    /// The host makes the offer, the controller the answer.
    pub role: Role,
    pub grant: &'a Grant,
    pub signer_device_id: Uuid,
    pub peer_device_id: Uuid,
    /// Which tunnel of the session this is, from 1.
    pub n: u32,
    pub signer_key: &'a [u8],
    /// The key of the offer that is answered. Empty in the offer.
    pub peer_key: &'a [u8],
    pub signer_nonce: [u8; NONCE_SIZE],
    pub peer_nonce: [u8; NONCE_SIZE],
}

impl TunnelBinding<'_> {
    pub fn message(&self) -> Vec<u8> {
        signed_fields(&[
            LABEL_TUNNEL_BINDING.as_bytes(),
            self.role.as_str().as_bytes(),
            self.grant.session_id.as_bytes(),
            self.signer_device_id.as_bytes(),
            self.peer_device_id.as_bytes(),
            &capability_hash(&self.grant.capabilities),
            &self.grant.policy_revision.to_be_bytes(),
            &self.grant.grant_expiry.to_be_bytes(),
            &self.n.to_be_bytes(),
            self.signer_key,
            self.peer_key,
            &self.signer_nonce,
            &self.peer_nonce,
        ])
    }
}

/// Everything one side needs to check the other side's `tunnel.offer` or `tunnel.answer`.
/// It is the only way to a tunnel's keys.
pub struct TunnelCheck<'a> {
    pub grant: &'a Grant,
    /// The role of the *sender*: the host's offer or the controller's answer.
    pub role: Role,
    pub own_device_id: Uuid,
    pub peer_device_id: Uuid,
    /// The key pinned for the peer on this device.
    pub peer_public_key: &'a [u8],
    pub own_nonce: [u8; NONCE_SIZE],
    /// The nonce the peer sent in `rtc.hello`.
    pub peer_nonce: [u8; NONCE_SIZE],
    /// Unix seconds now.
    pub now: u64,
    /// The number of the last tunnel of this session that got its keys; 0 before the first.
    pub last_n: u32,
}

impl TunnelCheck<'_> {
    /// Checks what the peer sent, and only then makes the keys with this side's own key, which
    /// must be the one it sent or is about to send. Any failure means: stop, send nothing,
    /// report PEER_UNVERIFIED.
    pub fn keys(&self, received: &wire::TunnelDescription, own: TunnelKey) -> Result<Keys, Error> {
        let binding = &received.binding;
        if binding.v != 1 {
            return Err(Error::Check("unknown binding version"));
        }
        if self.now >= self.grant.grant_expiry {
            return Err(Error::Check("the grant has expired"));
        }
        let (host, controller) = match self.role {
            Role::Offer => (self.peer_device_id, self.own_device_id),
            Role::Answer => (self.own_device_id, self.peer_device_id),
        };
        if host != self.grant.host_device_id || controller != self.grant.controller_device_id || host == controller {
            return Err(Error::Check("the grant does not name both devices"));
        }
        if binding.device_id != self.peer_device_id {
            return Err(Error::Check("the binding is from another device"));
        }
        if received.n <= self.last_n {
            return Err(Error::Check("the tunnel's number was used before"));
        }
        let signer_nonce: [u8; NONCE_SIZE] = decode(&binding.nonce)?.try_into().map_err(|_| Error::Check("bad nonce"))?;
        if signer_nonce != self.peer_nonce {
            return Err(Error::Check("the nonce is not the one from rtc.hello"));
        }
        let peer_key = decode(&received.key)?;
        let peer_point = PublicKey::from(parse_public_key(&peer_key)?);

        // Only the answer names the other side's key as well.
        let (other_role, named_by_peer, named_by_us): (Role, &[u8], &[u8]) = match self.role {
            Role::Offer => (Role::Answer, &[], &peer_key),
            Role::Answer => (Role::Offer, &own.public, &[]),
        };
        let theirs = TunnelBinding {
            role: self.role,
            grant: self.grant,
            signer_device_id: self.peer_device_id,
            peer_device_id: self.own_device_id,
            n: received.n,
            signer_key: &peer_key,
            peer_key: named_by_peer,
            signer_nonce,
            peer_nonce: self.own_nonce,
        }
        .message();
        verify_signature(self.peer_public_key, &theirs, &binding.signature)?;

        let ours = TunnelBinding {
            role: other_role,
            grant: self.grant,
            signer_device_id: self.own_device_id,
            peer_device_id: self.peer_device_id,
            n: received.n,
            signer_key: &own.public,
            peer_key: named_by_us,
            signer_nonce: self.own_nonce,
            peer_nonce: signer_nonce,
        }
        .message();
        let (offer, answer) = if self.role == Role::Offer { (&theirs, &ours) } else { (&ours, &theirs) };
        let [host, controller] = derive(&own.exchange(&peer_point), offer, answer);
        let (send, receive) = if self.role == Role::Offer { (controller, host) } else { (host, controller) };
        Ok(Keys { send: Sealer::new(&send), receive: Opener::new(&receive) })
    }
}

/// SHA-256 of both signed messages: the keys belong to exactly this offer and answer.
fn salt(offer: &[u8], answer: &[u8]) -> [u8; 32] {
    sha256(&[offer, answer].concat())
}

/// The key for what the host sends and the key for what the controller sends.
fn derive(secret: &SharedSecret, offer: &[u8], answer: &[u8]) -> [Zeroizing<[u8; 32]>; 2] {
    let hkdf = secret.extract::<Sha256>(Some(&salt(offer, answer)));
    [INFO_HOST, INFO_CONTROLLER].map(|info| {
        let mut key = Zeroizing::new([0; 32]);
        hkdf.expand(info, &mut *key).expect("32 bytes are not too many for HKDF-SHA256");
        key
    })
}

/// The two halves of a tunnel, one key for each direction. They are wiped when dropped.
pub struct Keys {
    pub send: Sealer,
    pub receive: Opener,
}

/// The first bytes of a frame, which are also the data the seal covers unencrypted.
fn header(kind: u8, counter: u64) -> [u8; HEADER_SIZE] {
    let mut out = [kind; HEADER_SIZE];
    out[1..].copy_from_slice(&counter.to_be_bytes());
    out
}

fn iv(counter: u64) -> [u8; 12] {
    let mut out = [0; 12];
    out[4..].copy_from_slice(&counter.to_be_bytes());
    out
}

fn known(kind: u8) -> bool {
    (1..=6).contains(&kind)
}

/// Seals what this side sends.
pub struct Sealer {
    cipher: Aes256Gcm,
    next: u64,
}

impl Sealer {
    fn new(key: &[u8; 32]) -> Self {
        Sealer { cipher: Aes256Gcm::new(key.into()), next: 0 }
    }

    /// One frame, to be sent in the order they were sealed. What is refused here uses up no
    /// counter, so the tunnel goes on.
    pub fn seal(&mut self, kind: u8, data: &[u8]) -> Result<Vec<u8>, Error> {
        if !known(kind) {
            return Err(Error::Check("unknown kind of frame"));
        }
        if data.len() > MAX_CONTENT {
            return Err(Error::Check("too much for one frame"));
        }
        if self.next > LAST_COUNTER {
            return Err(Error::Check("the tunnel has no counters left"));
        }
        let frame = self.seal_unchecked(kind, self.next, data)?;
        self.next += 1;
        Ok(frame)
    }

    fn seal_unchecked(&self, kind: u8, counter: u64, data: &[u8]) -> Result<Vec<u8>, Error> {
        let header = header(kind, counter);
        let mut frame = Vec::with_capacity(HEADER_SIZE + data.len() + TAG_SIZE);
        frame.extend_from_slice(&header);
        frame.extend_from_slice(data);
        let tag = self
            .cipher
            .encrypt_inout_detached(&iv(counter).into(), &header, (&mut frame[HEADER_SIZE..]).into())
            .map_err(|_| Error::Check("the frame could not be sealed"))?;
        frame.extend_from_slice(&tag);
        Ok(frame)
    }
}

/// Opens what the other side sends.
pub struct Opener {
    /// Gone after the first frame that was refused.
    cipher: Option<Aes256Gcm>,
    next: u64,
}

impl Opener {
    fn new(key: &[u8; 32]) -> Self {
        Opener { cipher: Some(Aes256Gcm::new(key.into())), next: 0 }
    }

    /// The kind and content of the next frame. Anything but exactly the next one is refused,
    /// and after that nothing is opened any more: the caller ends the tunnel.
    pub fn open(&mut self, frame: &[u8]) -> Result<(u8, Vec<u8>), Error> {
        let opened = self.open_next(frame);
        if opened.is_err() {
            self.cipher = None;
        }
        opened
    }

    fn open_next(&mut self, frame: &[u8]) -> Result<(u8, Vec<u8>), Error> {
        let cipher = self.cipher.as_ref().ok_or(Error::Check("the tunnel has ended"))?;
        if self.next > LAST_COUNTER {
            return Err(Error::Check("the tunnel has no counters left"));
        }
        if frame.len() < HEADER_SIZE + TAG_SIZE || frame.len() > HEADER_SIZE + MAX_CONTENT + TAG_SIZE {
            return Err(Error::Check("a frame of a wrong size"));
        }
        let (head, sealed) = frame.split_at(HEADER_SIZE);
        let (data, tag) = sealed.split_at(sealed.len() - TAG_SIZE);
        let kind = head[0];
        if !known(kind) {
            return Err(Error::Check("unknown kind of frame"));
        }
        if head != header(kind, self.next) {
            return Err(Error::Check("not the next frame"));
        }
        let tag: [u8; TAG_SIZE] = tag.try_into().expect("sixteen bytes");
        let mut data = data.to_vec();
        cipher
            .decrypt_inout_detached(&iv(self.next).into(), head, data.as_mut_slice().into(), &tag.into())
            .map_err(|_| Error::Check("the frame was changed on the way"))?;
        self.next += 1;
        Ok((kind, data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DeviceKey, encode, verify_signature};
    use serde_json::Value;

    fn vectors() -> Value {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../contracts/vectors/tunnel.json");
        serde_json::from_str(&std::fs::read_to_string(path).expect("the vectors file")).expect("valid JSON")
    }

    fn bytes(v: &Value, key: &str) -> Vec<u8> {
        hex::decode(v[key].as_str().unwrap_or_else(|| panic!("{key} missing"))).expect("hex")
    }

    fn array<const N: usize>(v: &Value, key: &str) -> [u8; N] {
        bytes(v, key).try_into().expect("the right length")
    }

    /// One end of the session in the vectors, with its keys.
    struct End {
        role: Role,
        device_id: Uuid,
        device_key: DeviceKey,
        nonce: [u8; NONCE_SIZE],
        tunnel_private: Vec<u8>,
        vector: Value,
    }

    impl End {
        fn new(v: &Value, name: &str, role: Role) -> Self {
            let e = &v[name];
            End {
                role,
                device_id: Uuid::from_bytes(array(e, "device_id_hex")),
                device_key: DeviceKey::from_bytes(&bytes(e, "device_private_key_hex")).unwrap(),
                nonce: array(e, "nonce_hex"),
                tunnel_private: bytes(e, "tunnel_private_key_hex"),
                vector: e.clone(),
            }
        }

        fn tunnel_key(&self) -> TunnelKey {
            TunnelKey::from_private(SecretKey::from_slice(&self.tunnel_private).unwrap())
        }

        /// What this end sends, with the signature of the vectors.
        fn sent(&self, n: u32) -> wire::TunnelDescription {
            self.signed(n, encode(self.tunnel_key().public_key()), self.vector["signature_base64url"].as_str().unwrap().to_owned())
        }

        fn signed(&self, n: u32, key: String, signature: String) -> wire::TunnelDescription {
            wire::TunnelDescription {
                n,
                key,
                binding: wire::Binding { v: 1, device_id: self.device_id, nonce: encode(&self.nonce), signature },
            }
        }
    }

    struct Session {
        grant: Grant,
        n: u32,
        host: End,
        controller: End,
        v: Value,
    }

    impl Session {
        fn new() -> Self {
            let v = vectors();
            let (host, controller) = (End::new(&v, "host", Role::Offer), End::new(&v, "controller", Role::Answer));
            let grant = Grant {
                session_id: Uuid::from_bytes(array(&v, "session_id_hex")),
                host_device_id: host.device_id,
                controller_device_id: controller.device_id,
                capabilities: serde_json::from_value(v["capabilities"].clone()).unwrap(),
                policy_revision: v["policy_revision"].as_u64().unwrap(),
                grant_expiry: v["grant_expiry_unix"].as_u64().unwrap(),
            };
            let n = v["n"].as_u64().unwrap() as u32;
            Session { grant, n, host, controller, v }
        }

        fn message(&self, signer: &End, peer: &End, signer_key: &[u8], peer_key: &[u8]) -> Vec<u8> {
            TunnelBinding {
                role: signer.role,
                grant: &self.grant,
                signer_device_id: signer.device_id,
                peer_device_id: peer.device_id,
                n: self.n,
                signer_key,
                peer_key,
                signer_nonce: signer.nonce,
                peer_nonce: peer.nonce,
            }
            .message()
        }

        fn offer(&self) -> Vec<u8> {
            self.message(&self.host, &self.controller, self.host.tunnel_key().public_key(), &[])
        }

        fn answer(&self) -> Vec<u8> {
            self.message(&self.controller, &self.host, self.controller.tunnel_key().public_key(), self.host.tunnel_key().public_key())
        }

        /// How `own` checks what `peer` sent.
        fn check<'a>(&'a self, own: &End, peer: &End, peer_public_key: &'a [u8]) -> TunnelCheck<'a> {
            TunnelCheck {
                grant: &self.grant,
                role: peer.role,
                own_device_id: own.device_id,
                peer_device_id: peer.device_id,
                peer_public_key,
                own_nonce: own.nonce,
                peer_nonce: peer.nonce,
                now: 1_700_000_000,
                last_n: self.n - 1,
            }
        }

        fn keys(&self, own: &End, peer: &End) -> Keys {
            let public = peer.device_key.public_key();
            self.check(own, peer, &public).keys(&peer.sent(self.n), own.tunnel_key()).expect("a correct description")
        }

        /// The keys of the host and of the controller.
        fn both(&self) -> (Keys, Keys) {
            (self.keys(&self.host, &self.controller), self.keys(&self.controller, &self.host))
        }
    }

    #[test]
    fn both_signed_messages_match_the_vectors() {
        let s = Session::new();
        for (end, message) in [(&s.host, s.offer()), (&s.controller, s.answer())] {
            assert_eq!(message, bytes(&end.vector, "message_hex"));
            let public = end.device_key.public_key();
            assert_eq!(encode(&public), end.vector["device_public_key_base64url"].as_str().unwrap());
            assert_eq!(encode(end.tunnel_key().public_key()), end.vector["tunnel_public_key_base64url"].as_str().unwrap());
            verify_signature(&public, &message, end.vector["signature_base64url"].as_str().unwrap()).expect("the vector's signature");
        }
    }

    #[test]
    fn the_derived_keys_match_the_vectors() {
        let s = Session::new();
        for (own, peer) in [(&s.host, &s.controller), (&s.controller, &s.host)] {
            let public = PublicKey::from_sec1_bytes(peer.tunnel_key().public_key()).unwrap();
            let secret = own.tunnel_key().exchange(&public);
            assert_eq!(secret.raw_secret_bytes().to_vec(), bytes(&s.v, "shared_secret_hex"));
            assert_eq!(salt(&s.offer(), &s.answer()).to_vec(), bytes(&s.v, "salt_hex"));
            let [host, controller] = derive(&secret, &s.offer(), &s.answer());
            assert_eq!(host.to_vec(), bytes(&s.host.vector, "key_hex"));
            assert_eq!(controller.to_vec(), bytes(&s.controller.vector, "key_hex"));
        }
    }

    #[test]
    fn the_sealed_frames_match_the_vectors() {
        let s = Session::new();
        let (mut host, mut controller) = s.both();
        for (end, send, receive) in
            [(&s.host, &mut host.send, &mut controller.receive), (&s.controller, &mut controller.send, &mut host.receive)]
        {
            let frames = end.vector["frames"].as_array().unwrap();
            assert_eq!(frames.len(), 2);
            for f in frames {
                let (kind, data) = (f["kind"].as_u64().unwrap() as u8, bytes(f, "data_hex"));
                assert_eq!(send.seal(kind, &data).unwrap(), bytes(f, "frame_hex"));
                assert_eq!(receive.open(&bytes(f, "frame_hex")).unwrap(), (kind, data));
            }
        }
    }

    #[test]
    fn fresh_keys_work_both_ways_and_differ_each_time() {
        let s = Session::new();
        let (host_key, controller_key) = (TunnelKey::generate().unwrap(), TunnelKey::generate().unwrap());
        let (host_public, controller_public) = (*host_key.public_key(), *controller_key.public_key());
        assert_ne!(host_public, controller_public);
        assert_eq!(host_public[0], 4);

        let signature = s.host.device_key.sign(&s.message(&s.host, &s.controller, &host_public, &[]));
        let offer = s.host.signed(s.n, encode(&host_public), signature);
        let mut controller = s.check(&s.controller, &s.host, &s.host.device_key.public_key()).keys(&offer, controller_key).unwrap();

        let signature = s.controller.device_key.sign(&s.message(&s.controller, &s.host, &controller_public, &host_public));
        let answer = s.controller.signed(s.n, encode(&controller_public), signature);
        let mut host = s.check(&s.host, &s.controller, &s.controller.device_key.public_key()).keys(&answer, host_key).unwrap();

        for data in [&b""[..], b"a", &[7; MAX_CONTENT]] {
            let frame = host.send.seal(5, data).unwrap();
            assert_eq!(frame.len(), data.len() + 25);
            assert_eq!(controller.receive.open(&frame).unwrap(), (5, data.to_vec()));
            let frame = controller.send.seal(1, data).unwrap();
            assert_eq!(host.receive.open(&frame).unwrap(), (1, data.to_vec()));
        }
    }

    /// Every way a description can be wrong gives an error and no keys.
    #[test]
    fn there_are_no_keys_without_the_check() {
        let s = Session::new();
        for (own, peer) in [(&s.controller, &s.host), (&s.host, &s.controller)] {
            let public = peer.device_key.public_key();
            let good = peer.sent(s.n);
            let check = || s.check(own, peer, &public);
            let refused = |check: TunnelCheck, sent: &wire::TunnelDescription| check.keys(sent, own.tunnel_key()).err().expect("refused");
            assert!(check().keys(&good, own.tunnel_key()).is_ok());

            // The signature: another device key, another session, more rights, an old nonce of this side, a changed number.
            let substitute = DeviceKey::generate().unwrap().public_key();
            assert_eq!(refused(TunnelCheck { peer_public_key: &substitute, ..check() }, &good), Error::Signature);
            for change in [
                (|g| g.session_id = Uuid::from_bytes([7; 16])) as fn(&mut Grant),
                |g| g.capabilities.push("files".into()),
                |g| g.policy_revision += 1,
                |g| g.grant_expiry += 1,
            ] {
                let mut grant = s.grant.clone();
                change(&mut grant);
                assert_eq!(refused(TunnelCheck { grant: &grant, ..check() }, &good), Error::Signature);
            }
            assert_eq!(refused(TunnelCheck { own_nonce: [9; 32], ..check() }, &good), Error::Signature);
            assert_eq!(refused(check(), &peer.sent(s.n + 1)), Error::Signature);
            let mut unsigned = good.clone();
            unsigned.binding.signature = String::new();
            assert_eq!(refused(check(), &unsigned), Error::Signature);

            // A key the server put in place of the peer's.
            let swapped = wire::TunnelDescription { key: encode(TunnelKey::generate().unwrap().public_key()), ..good.clone() };
            assert_eq!(refused(check(), &swapped), Error::Signature);

            // Version, sender, nonce, expiry, number.
            let mut other = good.clone();
            other.binding.v = 2;
            assert_eq!(refused(check(), &other), Error::Check("unknown binding version"));
            let mut other = good.clone();
            other.binding.device_id = own.device_id;
            assert_eq!(refused(check(), &other), Error::Check("the binding is from another device"));
            assert_eq!(
                refused(TunnelCheck { peer_nonce: [9; 32], ..check() }, &good),
                Error::Check("the nonce is not the one from rtc.hello")
            );
            assert_eq!(refused(TunnelCheck { now: s.grant.grant_expiry, ..check() }, &good), Error::Check("the grant has expired"));
            for last_n in [s.n, s.n + 1, u32::MAX] {
                assert_eq!(refused(TunnelCheck { last_n, ..check() }, &good), Error::Check("the tunnel's number was used before"));
            }
            assert_eq!(refused(TunnelCheck { last_n: 0, ..check() }, &peer.sent(0)), Error::Check("the tunnel's number was used before"));

            // The offer comes from the host and the answer from the controller, never the other way round.
            let other_role = if peer.role == Role::Offer { Role::Answer } else { Role::Offer };
            assert_eq!(refused(TunnelCheck { role: other_role, ..check() }, &good), Error::Check("the grant does not name both devices"));
            assert_eq!(
                refused(TunnelCheck { own_device_id: Uuid::nil(), ..check() }, &good),
                Error::Check("the grant does not name both devices")
            );
        }
    }

    /// The answer names the key of the offer it belongs to: it is no use for another one.
    #[test]
    fn an_answer_to_an_earlier_offer_is_refused() {
        let s = Session::new();
        let public = s.controller.device_key.public_key();
        let result = s.check(&s.host, &s.controller, &public).keys(&s.controller.sent(s.n), TunnelKey::generate().unwrap());
        assert_eq!(result.err(), Some(Error::Signature));
    }

    /// Refused also when the peer itself signed it.
    #[test]
    fn a_key_that_is_not_a_whole_point_on_the_curve_is_refused() {
        let s = Session::new();
        let good = *s.host.tunnel_key().public_key();
        let mut off_the_curve = good.to_vec();
        off_the_curve[40] ^= 0xff;
        let mut compressed = good[..33].to_vec();
        compressed[0] = 2 + (good[64] & 1);
        let mut hybrid = good.to_vec();
        hybrid[0] = 6 + (good[64] & 1);
        let longer = [&good[..], &[0]].concat();
        for key in [off_the_curve, compressed, hybrid, good[..64].to_vec(), longer, vec![0], vec![]] {
            let signature = s.host.device_key.sign(&s.message(&s.host, &s.controller, &key, &[]));
            let offer = s.host.signed(s.n, encode(&key), signature);
            let public = s.host.device_key.public_key();
            let result = s.check(&s.controller, &s.host, &public).keys(&offer, s.controller.tunnel_key());
            assert_eq!(result.err(), Some(Error::PublicKey), "{key:02x?}");
        }
    }

    /// Whatever is refused, the next correct frame is refused too.
    #[test]
    fn a_wrong_frame_ends_the_tunnel() {
        let s = Session::new();
        let (host, _) = s.both();
        let mut sealer = host.send;
        let frames: Vec<_> = (0..4).map(|i| sealer.seal(1, &[i; 20]).unwrap()).collect();
        let next = &frames[2];

        let mut wrong: Vec<(String, Vec<u8>)> = vec![
            ("the first again".into(), frames[0].clone()),
            ("the last again".into(), frames[1].clone()),
            ("one skipped".into(), frames[3].clone()),
            ("one byte more".into(), [&next[..], &[0]].concat()),
            ("another kind".into(), [&[2], &next[1..]].concat()),
            ("too much content".into(), [&next[..9], &vec![0; MAX_CONTENT + 17][..]].concat()),
        ];
        wrong.extend((0..next.len()).map(|i| {
            let mut changed = next.clone();
            changed[i] ^= 1;
            (format!("byte {i} changed"), changed)
        }));
        wrong.extend((0..next.len()).map(|length| (format!("cut to {length} bytes"), next[..length].to_vec())));

        for (name, frame) in wrong {
            let (_, controller) = s.both();
            let mut opener = controller.receive;
            assert_eq!(opener.open(&frames[0]).unwrap().1, [0; 20]);
            assert_eq!(opener.open(&frames[1]).unwrap().1, [1; 20]);
            assert!(opener.open(&frame).is_err(), "{name} was taken");
            assert_eq!(opener.open(next), Err(Error::Check("the tunnel has ended")), "after {name}");
        }
    }

    #[test]
    fn a_frame_of_the_other_direction_is_refused() {
        let s = Session::new();
        let (mut host, _) = s.both();
        let own = host.send.seal(1, b"back to the sender").unwrap();
        assert!(host.receive.open(&own).is_err());
    }

    #[test]
    fn only_known_kinds_and_sizes_are_sealed_and_opened() {
        let s = Session::new();
        let (mut host, _) = s.both();
        for kind in [0, 7, 255] {
            assert_eq!(host.send.seal(kind, b"x"), Err(Error::Check("unknown kind of frame")));
        }
        assert_eq!(host.send.seal(1, &[0; MAX_CONTENT + 1]), Err(Error::Check("too much for one frame")));

        // Sealed with the right key by an end that does not keep to the rules.
        for (kind, length) in [(0, 1), (7, 1), (1, MAX_CONTENT + 1)] {
            let (host, mut controller) = s.both();
            let frame = host.send.seal_unchecked(kind, 0, &vec![0; length]).unwrap();
            assert!(controller.receive.open(&frame).is_err());
        }

        // What was refused used up no counter.
        let (_, mut controller) = s.both();
        for kind in 1..=6 {
            assert_eq!(controller.receive.open(&host.send.seal(kind, b"x").unwrap()).unwrap(), (kind, b"x".to_vec()));
        }
    }

    #[test]
    fn the_counter_never_starts_again() {
        let s = Session::new();
        let (mut host, mut controller) = s.both();
        host.send.next = (1 << 53) - 1;
        controller.receive.next = (1 << 53) - 1;
        let last = host.send.seal(1, b"last").unwrap();
        assert_eq!(last[1..9], [0, 0x1f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
        assert_eq!(controller.receive.open(&last).unwrap().1, b"last");
        for _ in 0..2 {
            assert_eq!(host.send.seal(1, b"one more"), Err(Error::Check("the tunnel has no counters left")));
        }
        let beyond = host.send.seal_unchecked(1, 1 << 53, b"one more").unwrap();
        assert!(controller.receive.open(&beyond).is_err());
    }
}
