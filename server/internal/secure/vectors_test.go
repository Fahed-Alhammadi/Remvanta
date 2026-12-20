package secure

import (
	"bytes"
	"crypto/ecdsa"
	"crypto/ed25519"
	"crypto/elliptic"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"os"
	"testing"
)

// The vectors file is the shared truth for every implementation of the signed messages:
// this Go code and, from Phase 2, the Rust core. Each must build the same bytes from the
// same inputs and accept the same signatures. The file is written once, with
// REMVANTA_WRITE_VECTORS=1, and after that only read.
const vectorsPath = "../../../contracts/vectors/signed-messages.json"

type vectorFile struct {
	Note             string `json:"note"`
	DevicePriv       string `json:"device_private_key_hex"`
	DevicePub        string `json:"device_public_key_base64url"`
	Fingerprint      string `json:"device_key_fingerprint_hex"`
	VerificationCode string `json:"device_verification_code"`
	ServerSeed       string `json:"server_signing_seed_hex"`
	ServerPub        string `json:"server_signing_key_base64url"`

	CapabilityHash struct {
		Capabilities []string `json:"capabilities"`
		Hash         string   `json:"sha256_hex"`
	} `json:"capability_hash"`
	Enroll struct {
		Code      string `json:"enrollment_code"`
		Nonce     string `json:"nonce_hex"`
		Message   string `json:"message_hex"`
		Signature string `json:"signature_base64url"`
	} `json:"enroll"`
	DeviceAuth struct {
		DeviceID  string `json:"device_id_hex"`
		Nonce     string `json:"nonce_hex"`
		Message   string `json:"message_hex"`
		Signature string `json:"signature_base64url"`
	} `json:"device_auth"`
	Authorization struct {
		SessionID      string   `json:"session_id_hex"`
		HostID         string   `json:"host_device_id_hex"`
		ControllerID   string   `json:"controller_device_id_hex"`
		Capabilities   []string `json:"capabilities"`
		PolicyRevision uint64   `json:"policy_revision"`
		GrantExpiry    uint64   `json:"grant_expiry_unix"`
		Message        string   `json:"message_hex"`
		Signature      string   `json:"signature_base64url"`
	} `json:"authorization"`
	PeerBinding struct {
		Role            string   `json:"role"`
		SessionID       string   `json:"session_id_hex"`
		SignerID        string   `json:"signer_device_id_hex"`
		PeerID          string   `json:"peer_device_id_hex"`
		Capabilities    []string `json:"capabilities"`
		PolicyRevision  uint64   `json:"policy_revision"`
		GrantExpiry     uint64   `json:"grant_expiry_unix"`
		DTLSFingerprint string   `json:"dtls_fingerprint_hex"`
		SignerNonce     string   `json:"signer_nonce_hex"`
		PeerNonce       string   `json:"peer_nonce_hex"`
		Message         string   `json:"message_hex"`
		Signature       string   `json:"signature_base64url"`
	} `json:"peer_binding"`
	// Added with 0.3.0. Everything above it stays byte for byte what it was.
	UserStatement *userStatementVector `json:"user_statement,omitempty"`
}

type userStatementVector struct {
	SessionID  string `json:"session_id_hex"`
	UserID     string `json:"user_id_hex"`
	Role       string `json:"role"`
	VerifiedAt uint64 `json:"verified_at_unix"`
	Message    string `json:"message_hex"`
	Signature  string `json:"signature_base64url"`
}

// What the file was before the user statement was added to it (SHA-256).
const olderVectors = "1fbf48c09100971d673543caeec454b518ac1980e1051a09fb672acefdcfb968"

func readVectors(t *testing.T) vectorFile {
	t.Helper()
	raw, err := os.ReadFile(vectorsPath)
	if err != nil {
		t.Fatal(err)
	}
	var v vectorFile
	if err := json.Unmarshal(raw, &v); err != nil {
		t.Fatal(err)
	}
	return v
}

// The older entries are what installed apps check against: adding a message must never
// rewrite them. (Their ECDSA signatures differ each time they are made.)
func TestOlderVectorsAreUntouched(t *testing.T) {
	v := readVectors(t)
	v.UserStatement = nil
	raw, _ := json.MarshalIndent(v, "", "  ")
	sum := sha256.Sum256(append(raw, '\n'))
	if hex.EncodeToString(sum[:]) != olderVectors {
		t.Error("an entry that existed before the user statement has changed")
	}
}

func TestUserStatementVector(t *testing.T) {
	if os.Getenv("REMVANTA_WRITE_USER_VECTOR") != "" {
		v := readVectors(t)
		session, user := seq(0xc0, 16), seq(0xe0, 16)
		m := UserStatementMessage([16]byte(session), [16]byte(user), "admin", 1797000000)
		server := ed25519.NewKeyFromSeed(unhex(t, v.ServerSeed))
		v.UserStatement = &userStatementVector{SessionID: hex.EncodeToString(session), UserID: hex.EncodeToString(user), Role: "admin",
			VerifiedAt: 1797000000, Message: hex.EncodeToString(m), Signature: Encode(ed25519.Sign(server, m))}
		raw, _ := json.MarshalIndent(v, "", "  ")
		if err := os.WriteFile(vectorsPath, append(raw, '\n'), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	v := readVectors(t)
	u := v.UserStatement
	if u == nil {
		t.Fatal("the vectors have no user statement")
	}
	serverKey, _ := Decode(v.ServerPub)
	sig, _ := Decode(u.Signature)
	message := UserStatementMessage(id16(t, u.SessionID), id16(t, u.UserID), u.Role, u.VerifiedAt)
	// The literal layout, written out once: label, session, user, role, time.
	want := "0000001072656d76616e74612f757365722f7631" + "00000010" + u.SessionID + "00000010" + u.UserID + "0000000561646d696e" + "00000008000000006b1c0b40"
	if hex.EncodeToString(message) != want || u.Message != want {
		t.Errorf("the bytes to sign are %x", message)
	}
	if !ed25519.Verify(serverKey, message, sig) {
		t.Error("the vector's signature does not verify")
	}
	for name, other := range map[string][]byte{
		"another session":  UserStatementMessage(id16(t, v.Authorization.HostID), id16(t, u.UserID), u.Role, u.VerifiedAt),
		"another user":     UserStatementMessage(id16(t, u.SessionID), id16(t, u.SessionID), u.Role, u.VerifiedAt),
		"a higher role":    UserStatementMessage(id16(t, u.SessionID), id16(t, u.UserID), "owner", u.VerifiedAt),
		"a later proof":    UserStatementMessage(id16(t, u.SessionID), id16(t, u.UserID), u.Role, u.VerifiedAt+1),
		"the grant itself": unhex(t, v.Authorization.Message),
	} {
		if ed25519.Verify(serverKey, other, sig) {
			t.Errorf("the signature still verifies for %s", name)
		}
	}
}

func unhex(t *testing.T, s string) []byte {
	t.Helper()
	b, err := hex.DecodeString(s)
	if err != nil {
		t.Fatalf("bad hex in vectors: %v", err)
	}
	return b
}

func id16(t *testing.T, s string) (out [16]byte) {
	copy(out[:], unhex(t, s))
	return out
}

func seq(start byte, n int) []byte {
	b := make([]byte, n)
	for i := range b {
		b[i] = start + byte(i)
	}
	return b
}

func (v *vectorFile) binding(t *testing.T) PeerBinding {
	p := v.PeerBinding
	return PeerBinding{Role: p.Role, SessionID: id16(t, p.SessionID), SignerDeviceID: id16(t, p.SignerID), PeerDeviceID: id16(t, p.PeerID),
		Capabilities: p.Capabilities, PolicyRevision: p.PolicyRevision, GrantExpiry: p.GrantExpiry,
		DTLSFingerprint: unhex(t, p.DTLSFingerprint), SignerNonce: unhex(t, p.SignerNonce), PeerNonce: unhex(t, p.PeerNonce)}
}

func writeVectors(t *testing.T) {
	var v vectorFile
	v.Note = "Test keys only. Never use them for anything real. Signed messages are length-prefixed fields; see docs/security/peer-binding.md. ECDSA signatures are r||s over SHA-256 of the message; they differ every time they are made, so check them by verifying, not by comparing."
	priv := seq(0x11, 32)
	key, err := ecdsa.ParseRawPrivateKey(elliptic.P256(), priv)
	if err != nil {
		t.Fatal(err)
	}
	pub, _ := key.PublicKey.Bytes()
	v.DevicePriv, v.DevicePub, v.Fingerprint, v.VerificationCode = hex.EncodeToString(priv), Encode(pub), Fingerprint(pub), VerificationCode(pub)
	seed := seq(0x41, 32)
	server := ed25519.NewKeyFromSeed(seed)
	v.ServerSeed, v.ServerPub = hex.EncodeToString(seed), Encode(server.Public().(ed25519.PublicKey))

	caps := []string{"view", "control", "clipboard"}
	v.CapabilityHash.Capabilities, v.CapabilityHash.Hash = caps, hex.EncodeToString(CapabilityHash(caps))

	v.Enroll.Code, v.Enroll.Nonce = "ABCD-EFGH-2345-QRST-UVWX", hex.EncodeToString(seq(0x80, 32))
	m := EnrollMessage(v.Enroll.Code, seq(0x80, 32), pub)
	v.Enroll.Message, v.Enroll.Signature = hex.EncodeToString(m), sign(t, key, m)

	device, peer, session := seq(0xa0, 16), seq(0xb0, 16), seq(0xc0, 16)
	v.DeviceAuth.DeviceID, v.DeviceAuth.Nonce = hex.EncodeToString(device), hex.EncodeToString(seq(0x60, 32))
	m = DeviceAuthMessage([16]byte(device), seq(0x60, 32))
	v.DeviceAuth.Message, v.DeviceAuth.Signature = hex.EncodeToString(m), sign(t, key, m)

	a := &v.Authorization
	a.SessionID, a.HostID, a.ControllerID = hex.EncodeToString(session), hex.EncodeToString(device), hex.EncodeToString(peer)
	a.Capabilities, a.PolicyRevision, a.GrantExpiry = caps, 7, 1800000000
	m = AuthorizationMessage([16]byte(session), [16]byte(device), [16]byte(peer), caps, 7, 1800000000)
	a.Message, a.Signature = hex.EncodeToString(m), Encode(ed25519.Sign(server, m))

	p := &v.PeerBinding
	p.Role, p.SessionID, p.SignerID, p.PeerID = "offer", hex.EncodeToString(session), hex.EncodeToString(device), hex.EncodeToString(peer)
	p.Capabilities, p.PolicyRevision, p.GrantExpiry = caps, 7, 1800000000
	p.DTLSFingerprint, p.SignerNonce, p.PeerNonce = hex.EncodeToString(seq(0x20, 32)), hex.EncodeToString(seq(0x01, 32)), hex.EncodeToString(seq(0xd0, 32))
	m = v.binding(t).Message()
	p.Message, p.Signature = hex.EncodeToString(m), sign(t, key, m)

	raw, _ := json.MarshalIndent(v, "", "  ")
	if err := os.MkdirAll("../../../contracts/vectors", 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(vectorsPath, append(raw, '\n'), 0o644); err != nil {
		t.Fatal(err)
	}
}

func TestSignedMessageVectors(t *testing.T) {
	if os.Getenv("REMVANTA_WRITE_VECTORS") != "" {
		writeVectors(t)
	}
	raw, err := os.ReadFile(vectorsPath)
	if err != nil {
		t.Fatal(err)
	}
	var v vectorFile
	if err := json.Unmarshal(raw, &v); err != nil {
		t.Fatal(err)
	}
	pubKey, pub, err := ParsePublicKey(v.DevicePub)
	if err != nil {
		t.Fatal(err)
	}
	if Fingerprint(pub) != v.Fingerprint || VerificationCode(pub) != v.VerificationCode {
		t.Error("fingerprint or verification code differs from the vector")
	}
	if hex.EncodeToString(CapabilityHash([]string{"clipboard", "view", "control"})) != v.CapabilityHash.Hash {
		t.Error("the capability hash depends on the order of the names")
	}
	// The literal bytes, written out here once so a change in the layout cannot hide.
	sum := sha256.Sum256([]byte("clipboard\ncontrol\nview"))
	if hex.EncodeToString(sum[:]) != v.CapabilityHash.Hash {
		t.Error("the capability hash is not SHA-256 of the sorted names joined by newlines")
	}

	check := func(name string, got []byte, wantHex, signature string) {
		t.Helper()
		if hex.EncodeToString(got) != wantHex {
			t.Errorf("%s: the bytes to sign differ from the vector", name)
		}
		if !VerifySignature(pubKey, got, signature) {
			t.Errorf("%s: the vector's signature does not verify", name)
		}
	}
	check("enroll", EnrollMessage(v.Enroll.Code, unhex(t, v.Enroll.Nonce), pub), v.Enroll.Message, v.Enroll.Signature)
	check("device auth", DeviceAuthMessage(id16(t, v.DeviceAuth.DeviceID), unhex(t, v.DeviceAuth.Nonce)), v.DeviceAuth.Message, v.DeviceAuth.Signature)
	binding := v.binding(t)
	check("peer binding", binding.Message(), v.PeerBinding.Message, v.PeerBinding.Signature)

	a := v.Authorization
	message := AuthorizationMessage(id16(t, a.SessionID), id16(t, a.HostID), id16(t, a.ControllerID), a.Capabilities, a.PolicyRevision, a.GrantExpiry)
	serverKey, _ := Decode(v.ServerPub)
	sig, _ := Decode(a.Signature)
	if hex.EncodeToString(message) != a.Message || !ed25519.Verify(serverKey, message, sig) {
		t.Error("authorization: bytes or signature differ from the vector")
	}

	// Replay and substitution: the signature must not verify for any changed field.
	changes := map[string]func(*PeerBinding){
		"the other role":          func(b *PeerBinding) { b.Role = "answer" },
		"another session":         func(b *PeerBinding) { b.SessionID[0] ^= 1 },
		"another peer":            func(b *PeerBinding) { b.PeerDeviceID[0] ^= 1 },
		"signer and peer swapped": func(b *PeerBinding) { b.SignerDeviceID, b.PeerDeviceID = b.PeerDeviceID, b.SignerDeviceID },
		"a wider grant":           func(b *PeerBinding) { b.Capabilities = append([]string{"files"}, b.Capabilities...) },
		"another policy revision": func(b *PeerBinding) { b.PolicyRevision++ },
		"a later expiry":          func(b *PeerBinding) { b.GrantExpiry++ },
		"another certificate":     func(b *PeerBinding) { b.DTLSFingerprint = bytes.Repeat([]byte{9}, 32) },
		"an old nonce":            func(b *PeerBinding) { b.PeerNonce = bytes.Repeat([]byte{9}, 32) },
		"nonces swapped":          func(b *PeerBinding) { b.SignerNonce, b.PeerNonce = b.PeerNonce, b.SignerNonce },
	}
	for name, change := range changes {
		changed := v.binding(t)
		change(&changed)
		if VerifySignature(pubKey, changed.Message(), v.PeerBinding.Signature) {
			t.Errorf("the binding's signature still verifies with %s", name)
		}
	}
	// A signature for one purpose is not valid for another.
	if VerifySignature(pubKey, binding.Message(), v.Enroll.Signature) || VerifySignature(pubKey, binding.Message(), v.DeviceAuth.Signature) {
		t.Error("a signature made for another purpose verifies as a peer binding")
	}
}
