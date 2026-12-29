package secure

import (
	"bytes"
	"crypto/aes"
	"crypto/cipher"
	"crypto/ecdh"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/hkdf"
	"crypto/sha256"
	"encoding/binary"
	"encoding/hex"
	"encoding/json"
	"os"
	"testing"
)

// The tunnel's keys and frames are the business of the two ends: the server passes them on
// and has no code for them. These tests are the third writing of the same rules, next to the
// core's (Rust) and the page's (TypeScript). The file is written once, with
// REMVANTA_WRITE_TUNNEL_VECTORS=1 while it does not exist, and after that only read.
const tunnelVectorsPath = "../../../contracts/vectors/tunnel.json"

type tunnelFrame struct {
	Kind    byte   `json:"kind"`
	Counter uint64 `json:"counter"`
	Data    string `json:"data_hex"`
	Frame   string `json:"frame_hex"`
}

type tunnelEnd struct {
	DeviceID   string        `json:"device_id_hex"`
	DevicePriv string        `json:"device_private_key_hex"`
	DevicePub  string        `json:"device_public_key_base64url"`
	Nonce      string        `json:"nonce_hex"`
	TunnelPriv string        `json:"tunnel_private_key_hex"`
	TunnelPub  string        `json:"tunnel_public_key_base64url"`
	Message    string        `json:"message_hex"`
	Signature  string        `json:"signature_base64url"`
	Key        string        `json:"key_hex"`
	Frames     []tunnelFrame `json:"frames"`
}

type tunnelVectors struct {
	Note           string    `json:"note"`
	SessionID      string    `json:"session_id_hex"`
	Capabilities   []string  `json:"capabilities"`
	PolicyRevision uint64    `json:"policy_revision"`
	GrantExpiry    uint64    `json:"grant_expiry_unix"`
	N              uint32    `json:"n"`
	Host           tunnelEnd `json:"host"`
	Controller     tunnelEnd `json:"controller"`
	SharedSecret   string    `json:"shared_secret_hex"`
	Salt           string    `json:"salt_hex"`
}

type tunnelBinding struct {
	Role                    string
	SessionID, Signer, Peer []byte
	Capabilities            []string
	PolicyRevision          uint64
	GrantExpiry             uint64
	N                       uint32
	SignerKey, PeerKey      []byte
	SignerNonce, PeerNonce  []byte
}

func (b tunnelBinding) message() []byte {
	return SignedFields([]byte("remvanta/tunnel-binding/v1"), []byte(b.Role), b.SessionID, b.Signer, b.Peer,
		CapabilityHash(b.Capabilities), u64(b.PolicyRevision), u64(b.GrantExpiry), binary.BigEndian.AppendUint32(nil, b.N),
		b.SignerKey, b.PeerKey, b.SignerNonce, b.PeerNonce)
}

func (v *tunnelVectors) offer(t *testing.T) tunnelBinding {
	return tunnelBinding{Role: "offer", SessionID: unhex(t, v.SessionID), Signer: unhex(t, v.Host.DeviceID), Peer: unhex(t, v.Controller.DeviceID),
		Capabilities: v.Capabilities, PolicyRevision: v.PolicyRevision, GrantExpiry: v.GrantExpiry, N: v.N,
		SignerKey: unb64(t, v.Host.TunnelPub), SignerNonce: unhex(t, v.Host.Nonce), PeerNonce: unhex(t, v.Controller.Nonce)}
}

func (v *tunnelVectors) answer(t *testing.T) tunnelBinding {
	b := v.offer(t)
	b.Role, b.Signer, b.Peer = "answer", b.Peer, b.Signer
	b.SignerKey, b.PeerKey = unb64(t, v.Controller.TunnelPub), b.SignerKey
	b.SignerNonce, b.PeerNonce = b.PeerNonce, b.SignerNonce
	return b
}

func unb64(t *testing.T, s string) []byte {
	t.Helper()
	b, err := Decode(s)
	if err != nil {
		t.Fatalf("bad base64url in vectors: %v", err)
	}
	return b
}

// derive gives the shared secret, the salt, and the keys for what the host and the controller send.
func (v *tunnelVectors) derive(t *testing.T) (secret, salt, host, controller []byte) {
	t.Helper()
	exchange := func(private, public string) []byte {
		own, err := ecdh.P256().NewPrivateKey(unhex(t, private))
		if err != nil {
			t.Fatal(err)
		}
		peer, err := ecdh.P256().NewPublicKey(unb64(t, public))
		if err != nil {
			t.Fatal(err)
		}
		secret, err := own.ECDH(peer)
		if err != nil {
			t.Fatal(err)
		}
		return secret
	}
	secret = exchange(v.Host.TunnelPriv, v.Controller.TunnelPub)
	if !bytes.Equal(secret, exchange(v.Controller.TunnelPriv, v.Host.TunnelPub)) {
		t.Fatal("the two ends get different secrets")
	}
	sum := sha256.Sum256(append(v.offer(t).message(), v.answer(t).message()...))
	expand := func(info string) []byte {
		key, err := hkdf.Key(sha256.New, secret, sum[:], info, 32)
		if err != nil {
			t.Fatal(err)
		}
		return key
	}
	return secret, sum[:], expand("remvanta/tunnel/v1 host"), expand("remvanta/tunnel/v1 controller")
}

func sealFrame(t *testing.T, key []byte, kind byte, counter uint64, data []byte) []byte {
	t.Helper()
	block, err := aes.NewCipher(key)
	if err != nil {
		t.Fatal(err)
	}
	gcm, err := cipher.NewGCM(block)
	if err != nil {
		t.Fatal(err)
	}
	header := binary.BigEndian.AppendUint64([]byte{kind}, counter)
	return gcm.Seal(bytes.Clone(header), append(make([]byte, 4), header[1:]...), data, header)
}

func writeTunnelVectors(t *testing.T) {
	if _, err := os.Stat(tunnelVectorsPath); err == nil {
		t.Fatal("the tunnel's vectors exist already: they are written once")
	}
	end := func(device, devicePriv, nonce, tunnelPriv byte) (e tunnelEnd, key *ecdsa.PrivateKey) {
		key, err := ecdsa.ParseRawPrivateKey(elliptic.P256(), seq(devicePriv, 32))
		if err != nil {
			t.Fatal(err)
		}
		pub, _ := key.PublicKey.Bytes()
		own, err := ecdh.P256().NewPrivateKey(seq(tunnelPriv, 32))
		if err != nil {
			t.Fatal(err)
		}
		e.DeviceID, e.DevicePriv, e.DevicePub = hex.EncodeToString(seq(device, 16)), hex.EncodeToString(seq(devicePriv, 32)), Encode(pub)
		e.Nonce = hex.EncodeToString(seq(nonce, 32))
		e.TunnelPriv, e.TunnelPub = hex.EncodeToString(own.Bytes()), Encode(own.PublicKey().Bytes())
		return e, key
	}
	v := tunnelVectors{
		Note:      "Test keys only. Never use them for anything real. The keys and frames of a session's tunnel; see docs/security/peer-binding.md. The host signs the offer, the controller the answer. key_hex seals what that end sends. ECDSA signatures differ every time they are made, so check them by verifying, not by comparing.",
		SessionID: hex.EncodeToString(seq(0xc0, 16)), Capabilities: []string{"view", "control", "clipboard"},
		PolicyRevision: 7, GrantExpiry: 1800000000, N: 258,
	}
	var hostKey, controllerKey *ecdsa.PrivateKey
	v.Host, hostKey = end(0xa0, 0x11, 0x01, 0x51)
	v.Controller, controllerKey = end(0xb0, 0x31, 0xd0, 0x71)
	offer, answer := v.offer(t).message(), v.answer(t).message()
	v.Host.Message, v.Host.Signature = hex.EncodeToString(offer), sign(t, hostKey, offer)
	v.Controller.Message, v.Controller.Signature = hex.EncodeToString(answer), sign(t, controllerKey, answer)
	secret, salt, host, controller := v.derive(t)
	v.SharedSecret, v.Salt = hex.EncodeToString(secret), hex.EncodeToString(salt)
	v.Host.Key, v.Controller.Key = hex.EncodeToString(host), hex.EncodeToString(controller)
	frame := func(key []byte, kind byte, counter uint64, data []byte) tunnelFrame {
		return tunnelFrame{Kind: kind, Counter: counter, Data: hex.EncodeToString(data), Frame: hex.EncodeToString(sealFrame(t, key, kind, counter, data))}
	}
	v.Host.Frames = []tunnelFrame{
		frame(host, 2, 0, []byte("\x01"+`{"t":"ok","bytes":5}`)),
		frame(host, 5, 1, append([]byte{3, 0, 0, 0, 1, 0, 0, 0, 1}, seq(0x65, 40)...)),
	}
	v.Controller.Frames = []tunnelFrame{
		frame(controller, 1, 0, []byte(`{"t":"path","to":"tunnel"}`)),
		frame(controller, 1, 1, []byte(`{"t":"key"}`)),
	}
	raw, _ := json.MarshalIndent(v, "", "  ")
	if err := os.WriteFile(tunnelVectorsPath, append(raw, '\n'), 0o644); err != nil {
		t.Fatal(err)
	}
}

func TestTunnelVectors(t *testing.T) {
	if os.Getenv("REMVANTA_WRITE_TUNNEL_VECTORS") != "" {
		writeTunnelVectors(t)
	}
	raw, err := os.ReadFile(tunnelVectorsPath)
	if err != nil {
		t.Fatal(err)
	}
	var v tunnelVectors
	if err := json.Unmarshal(raw, &v); err != nil {
		t.Fatal(err)
	}

	// The literal layout of both messages, written out once so a change cannot hide.
	key := func(e tunnelEnd) string { return "00000041" + hex.EncodeToString(unb64(t, e.TunnelPub)) }
	grant := "00000020b622dae0985745b2cd6dd17721565100fb689ee522db8740134b15141ab31bfb" + "000000080000000000000007" + "00000008000000006b49d200" + "0000000400000102"
	label := "0000001a72656d76616e74612f74756e6e656c2d62696e64696e672f7631"
	wantOffer := label + "000000056f66666572" + "00000010" + v.SessionID + "00000010" + v.Host.DeviceID + "00000010" + v.Controller.DeviceID +
		grant + key(v.Host) + "00000000" + "00000020" + v.Host.Nonce + "00000020" + v.Controller.Nonce
	wantAnswer := label + "00000006616e73776572" + "00000010" + v.SessionID + "00000010" + v.Controller.DeviceID + "00000010" + v.Host.DeviceID +
		grant + key(v.Controller) + key(v.Host) + "00000020" + v.Controller.Nonce + "00000020" + v.Host.Nonce

	for _, c := range []struct {
		name    string
		binding tunnelBinding
		literal string
		signer  tunnelEnd
	}{{"offer", v.offer(t), wantOffer, v.Host}, {"answer", v.answer(t), wantAnswer, v.Controller}} {
		message := c.binding.message()
		if hex.EncodeToString(message) != c.literal || c.signer.Message != c.literal {
			t.Errorf("%s: the bytes to sign are %x", c.name, message)
		}
		public, _, err := ParsePublicKey(c.signer.DevicePub)
		if err != nil {
			t.Fatal(err)
		}
		if !VerifySignature(public, message, c.signer.Signature) {
			t.Errorf("%s: the vector's signature does not verify", c.name)
		}
		for name, change := range map[string]func(*tunnelBinding){
			"another session":           func(b *tunnelBinding) { b.SessionID = seq(0, 16) },
			"signer and peer swapped":   func(b *tunnelBinding) { b.Signer, b.Peer = b.Peer, b.Signer },
			"a wider grant":             func(b *tunnelBinding) { b.Capabilities = append([]string{"files"}, b.Capabilities...) },
			"another policy revision":   func(b *tunnelBinding) { b.PolicyRevision++ },
			"a later expiry":            func(b *tunnelBinding) { b.GrantExpiry++ },
			"another tunnel":            func(b *tunnelBinding) { b.N++ },
			"another key":               func(b *tunnelBinding) { b.SignerKey = bytes.Repeat([]byte{4}, 65) },
			"another key of the peer":   func(b *tunnelBinding) { b.PeerKey = bytes.Repeat([]byte{4}, 65) },
			"another nonce":             func(b *tunnelBinding) { b.SignerNonce = seq(0, 32) },
			"another nonce of the peer": func(b *tunnelBinding) { b.PeerNonce = seq(0, 32) },
		} {
			changed := c.binding
			change(&changed)
			if VerifySignature(public, changed.message(), c.signer.Signature) {
				t.Errorf("%s: the signature still verifies with %s", c.name, name)
			}
		}
	}

	secret, salt, host, controller := v.derive(t)
	for name, pair := range map[string][2]string{
		"the shared secret":    {hex.EncodeToString(secret), v.SharedSecret},
		"the salt":             {hex.EncodeToString(salt), v.Salt},
		"the host's key":       {hex.EncodeToString(host), v.Host.Key},
		"the controller's key": {hex.EncodeToString(controller), v.Controller.Key},
	} {
		if pair[0] != pair[1] {
			t.Errorf("%s differs from the vector", name)
		}
	}
	for _, end := range []tunnelEnd{v.Host, v.Controller} {
		if len(end.Frames) != 2 {
			t.Fatal("there must be two frames each way")
		}
		for i, f := range end.Frames {
			if f.Counter != uint64(i) || hex.EncodeToString(sealFrame(t, unhex(t, end.Key), f.Kind, f.Counter, unhex(t, f.Data))) != f.Frame {
				t.Errorf("frame %d differs from the vector", i)
			}
		}
	}
}
