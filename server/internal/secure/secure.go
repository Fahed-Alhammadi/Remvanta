// Package secure holds the server's cryptographic building blocks. It has no database or
// HTTP code, so every function here can be tested on its own with fixed inputs.
package secure

import (
	"crypto/aes"
	"crypto/cipher"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha1"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/base32"
	"encoding/base64"
	"encoding/binary"
	"encoding/hex"
	"errors"
	"fmt"
	"math/big"
	"sort"
	"strconv"
	"strings"
	"time"

	"golang.org/x/crypto/argon2"
)

var b64 = base64.RawURLEncoding
var b32 = base32.StdEncoding.WithPadding(base32.NoPadding)

// ---------------------------------------------------------------- random values and tokens

// RandomBytes returns n bytes from the system's secure random source.
func RandomBytes(n int) []byte {
	b := make([]byte, n)
	if _, err := rand.Read(b); err != nil {
		panic("secure: system random source failed: " + err.Error())
	}
	return b
}

// NewToken returns a 256-bit random token as text. Only its hash is ever stored.
func NewToken() string { return b64.EncodeToString(RandomBytes(32)) }

// HashToken is what the database stores in place of a token.
func HashToken(token string) []byte {
	sum := sha256.Sum256([]byte(token))
	return sum[:]
}

// Equal compares two byte strings in constant time.
func Equal(a, b []byte) bool { return subtle.ConstantTimeCompare(a, b) == 1 }

// NewCode returns a one-time code of 100 random bits as five groups of four base32
// characters, for example ABCD-EFGH-2345-QRST-UVWX. Used for enrollment and recovery codes.
func NewCode() string {
	raw := b32.EncodeToString(RandomBytes(13))[:20]
	return groupsOfFour(raw)
}

// NormalizeCode removes the separators and case differences a person may type.
func NormalizeCode(code string) string {
	code = strings.ToUpper(strings.TrimSpace(code))
	return strings.NewReplacer("-", "", " ", "").Replace(code)
}

func groupsOfFour(s string) string {
	var parts []string
	for len(s) > 4 {
		parts = append(parts, s[:4])
		s = s[4:]
	}
	return strings.Join(append(parts, s), "-")
}

// ---------------------------------------------------------------- passwords (Argon2id)

// PasswordParams are the Argon2id costs. The defaults follow current OWASP guidance.
type PasswordParams struct {
	MemoryKiB uint32
	Time      uint32
	Threads   uint8
}

var DefaultPasswordParams = PasswordParams{MemoryKiB: 64 * 1024, Time: 3, Threads: 2}

// HashPassword returns a PHC-format Argon2id hash with a fresh salt.
func HashPassword(password string, p PasswordParams) string {
	salt := RandomBytes(16)
	key := argon2.IDKey([]byte(password), salt, p.Time, p.MemoryKiB, p.Threads, 32)
	return fmt.Sprintf("$argon2id$v=%d$m=%d,t=%d,p=%d$%s$%s", argon2.Version, p.MemoryKiB, p.Time, p.Threads,
		base64.RawStdEncoding.EncodeToString(salt), base64.RawStdEncoding.EncodeToString(key))
}

// VerifyPassword checks a password against a hash from HashPassword.
func VerifyPassword(password, encoded string) bool {
	parts := strings.Split(encoded, "$")
	if len(parts) != 6 || parts[1] != "argon2id" {
		return false
	}
	var version int
	var p PasswordParams
	if _, err := fmt.Sscanf(parts[2], "v=%d", &version); err != nil || version != argon2.Version {
		return false
	}
	if _, err := fmt.Sscanf(parts[3], "m=%d,t=%d,p=%d", &p.MemoryKiB, &p.Time, &p.Threads); err != nil {
		return false
	}
	// Refuse absurd costs from a corrupted row instead of allocating them.
	if p.MemoryKiB > 1024*1024 || p.Time > 16 || p.Threads == 0 || p.Threads > 16 {
		return false
	}
	salt, err1 := base64.RawStdEncoding.DecodeString(parts[4])
	want, err2 := base64.RawStdEncoding.DecodeString(parts[5])
	if err1 != nil || err2 != nil || len(want) == 0 {
		return false
	}
	got := argon2.IDKey([]byte(password), salt, p.Time, p.MemoryKiB, p.Threads, uint32(len(want)))
	return Equal(got, want)
}

// ---------------------------------------------------------------- sealing secrets at rest (AES-256-GCM)

// Sealer encrypts small secrets, such as TOTP seeds, before they are stored.
type Sealer struct{ aead cipher.AEAD }

func NewSealer(key []byte) (*Sealer, error) {
	if len(key) != 32 {
		return nil, errors.New("secure: sealing key must be 32 bytes")
	}
	block, err := aes.NewCipher(key)
	if err != nil {
		return nil, err
	}
	aead, err := cipher.NewGCM(block)
	if err != nil {
		return nil, err
	}
	return &Sealer{aead: aead}, nil
}

// Seal encrypts plaintext. The purpose is bound into the result, so a value sealed for one
// use cannot be opened as another.
func (s *Sealer) Seal(purpose string, plaintext []byte) []byte {
	nonce := RandomBytes(s.aead.NonceSize())
	return s.aead.Seal(nonce, nonce, plaintext, []byte(purpose))
}

func (s *Sealer) Open(purpose string, sealed []byte) ([]byte, error) {
	n := s.aead.NonceSize()
	if len(sealed) < n {
		return nil, errors.New("secure: sealed value too short")
	}
	return s.aead.Open(nil, sealed[:n], sealed[n:], []byte(purpose))
}

// ---------------------------------------------------------------- TOTP (RFC 6238, SHA-1, 6 digits, 30 s)

const totpStep = 30

// NewTOTPSecret returns a 160-bit secret in the base32 form authenticator apps expect.
func NewTOTPSecret() string { return b32.EncodeToString(RandomBytes(20)) }

func totpAt(secret string, counter uint64) (string, error) {
	key, err := b32.DecodeString(strings.ToUpper(strings.TrimSpace(secret)))
	if err != nil {
		return "", errors.New("secure: bad TOTP secret")
	}
	var msg [8]byte
	binary.BigEndian.PutUint64(msg[:], counter)
	mac := hmac.New(sha1.New, key)
	mac.Write(msg[:])
	sum := mac.Sum(nil)
	offset := sum[len(sum)-1] & 0x0f
	value := binary.BigEndian.Uint32(sum[offset:offset+4]) & 0x7fffffff
	return fmt.Sprintf("%06d", value%1_000_000), nil
}

// TOTPCode returns the code for a moment in time.
func TOTPCode(secret string, at time.Time) (string, error) {
	return totpAt(secret, uint64(at.Unix())/totpStep)
}

// VerifyTOTP accepts the code for the current 30 second step or one step either side. It
// returns the step that matched, so the caller can refuse a code that was already used:
// pass the last accepted step as after.
func VerifyTOTP(secret, code string, at time.Time, after int64) (step int64, ok bool) {
	now := at.Unix() / totpStep
	for _, candidate := range []int64{now, now - 1, now + 1} {
		if candidate <= after || candidate < 0 {
			continue
		}
		want, err := totpAt(secret, uint64(candidate))
		if err != nil {
			return 0, false
		}
		if Equal([]byte(want), []byte(code)) {
			return candidate, true
		}
	}
	return 0, false
}

// TOTPURL is the otpauth link an authenticator app reads from a QR code.
func TOTPURL(issuer, account, secret string) string {
	esc := func(s string) string { return strings.ReplaceAll(strings.ReplaceAll(s, "%", "%25"), " ", "%20") }
	label := esc(strings.ReplaceAll(issuer, ":", "")) + ":" + esc(strings.ReplaceAll(account, ":", ""))
	return "otpauth://totp/" + label + "?secret=" + secret + "&issuer=" + esc(issuer) + "&algorithm=SHA1&digits=6&period=" + strconv.Itoa(totpStep)
}

// ---------------------------------------------------------------- device keys (ECDSA P-256)

// Labels separate the purposes a device key signs for. See docs/security/peer-binding.md.
const (
	LabelEnroll        = "remvanta/enroll/v1"
	LabelDeviceAuth    = "remvanta/device-auth/v1"
	LabelPeerBinding   = "remvanta/peer-binding/v1"
	LabelAuthorization = "remvanta/session-authorization/v1"
	LabelUserStatement = "remvanta/user/v1"
	LabelJoinCommit    = "remvanta/join-commit/v1"
	LabelJoin          = "remvanta/join/v1"
	LabelJoinCode      = "remvanta/join-code/v1"
)

// PublicKeySize is the length of an uncompressed P-256 point: 0x04, X, Y.
const PublicKeySize = 65

// ParsePublicKey reads a base64url uncompressed P-256 point and rejects anything else,
// including points that are not on the curve.
func ParsePublicKey(encoded string) (*ecdsa.PublicKey, []byte, error) {
	raw, err := b64.DecodeString(encoded)
	if err != nil || len(raw) != PublicKeySize || raw[0] != 0x04 {
		return nil, nil, errors.New("secure: public key must be a 65-byte uncompressed P-256 point")
	}
	key, err := ecdsa.ParseUncompressedPublicKey(elliptic.P256(), raw)
	if err != nil {
		return nil, nil, errors.New("secure: public key is not a valid P-256 point")
	}
	return key, raw, nil
}

// Fingerprint is the SHA-256 of the raw public key, as hex.
func Fingerprint(rawPublicKey []byte) string {
	sum := sha256.Sum256(rawPublicKey)
	return hex.EncodeToString(sum[:])
}

// VerificationCode is what two people compare: the first 100 bits of the fingerprint as
// five groups of four base32 characters.
func VerificationCode(rawPublicKey []byte) string {
	sum := sha256.Sum256(rawPublicKey)
	return groupsOfFour(b32.EncodeToString(sum[:13])[:20])
}

// SignedFields is the exact byte string a device signs: each field as a 4-byte big-endian
// length followed by its bytes. Nothing is signed as JSON.
func SignedFields(fields ...[]byte) []byte {
	var out []byte
	for _, f := range fields {
		out = binary.BigEndian.AppendUint32(out, uint32(len(f)))
		out = append(out, f...)
	}
	return out
}

// EnrollMessage is what a device signs to prove it holds the key it enrolls with.
func EnrollMessage(enrollmentCode string, nonce, rawPublicKey []byte) []byte {
	codeHash := sha256.Sum256([]byte(NormalizeCode(enrollmentCode)))
	return SignedFields([]byte(LabelEnroll), codeHash[:], nonce, rawPublicKey)
}

// JoinCommitment is what a computer that asks to be added sends first. It fixes the secret
// before the server's nonce is known.
func JoinCommitment(rawPublicKey, secret []byte) []byte {
	sum := sha256.Sum256(SignedFields([]byte(LabelJoinCommit), rawPublicKey, secret))
	return sum[:]
}

// JoinMessage is what it signs when it shows the secret: proof that it holds the key.
func JoinMessage(requestID [16]byte, nonce, secret, rawPublicKey []byte) []byte {
	return SignedFields([]byte(LabelJoin), requestID[:], nonce, secret, rawPublicKey)
}

// JoinCode is what a person compares on the two screens: eight digits, for example
// "4827 - 1935". Neither side can choose it, because each fixed its part before it saw the other's.
func JoinCode(serverKey, rawPublicKey, secret, nonce []byte) string {
	sum := sha256.Sum256(SignedFields([]byte(LabelJoinCode), serverKey, rawPublicKey, secret, nonce))
	n := binary.BigEndian.Uint64(sum[:8]) % 100_000_000
	return fmt.Sprintf("%04d - %04d", n/10_000, n%10_000)
}

// DeviceAuthMessage is what a device signs to get a short-lived token.
func DeviceAuthMessage(deviceID [16]byte, nonce []byte) []byte {
	return SignedFields([]byte(LabelDeviceAuth), deviceID[:], nonce)
}

// CapabilityHash is SHA-256 of the capability names, sorted, joined with a newline.
func CapabilityHash(capabilities []string) []byte {
	sorted := append([]string(nil), capabilities...)
	sort.Strings(sorted)
	sum := sha256.Sum256([]byte(strings.Join(sorted, "\n")))
	return sum[:]
}

func u64(v uint64) []byte { return binary.BigEndian.AppendUint64(nil, v) }

// AuthorizationMessage is what the server signs when it grants a session.
func AuthorizationMessage(sessionID, hostID, controllerID [16]byte, capabilities []string, policyRevision, grantExpiry uint64) []byte {
	return SignedFields([]byte(LabelAuthorization), sessionID[:], hostID[:], controllerID[:], CapabilityHash(capabilities), u64(policyRevision), u64(grantExpiry))
}

// UserStatementMessage is what the server signs to tell a host who asked for a session:
// the person, their role, and when they last proved a second step (Unix seconds, 0 for
// never). It names the session, so it is of no use in another one. A host that lets
// people in with nobody there decides from this, not from an unsigned field.
func UserStatementMessage(sessionID, userID [16]byte, role string, verifiedAt uint64) []byte {
	return SignedFields([]byte(LabelUserStatement), sessionID[:], userID[:], []byte(role), u64(verifiedAt))
}

// PeerBinding holds the fields one endpoint signs to tie its WebRTC certificate to the
// session. Role is "offer" or "answer".
type PeerBinding struct {
	Role            string
	SessionID       [16]byte
	SignerDeviceID  [16]byte
	PeerDeviceID    [16]byte
	Capabilities    []string
	PolicyRevision  uint64
	GrantExpiry     uint64
	DTLSFingerprint []byte // 32 bytes
	SignerNonce     []byte // 32 bytes
	PeerNonce       []byte // 32 bytes
}

// Message is the exact byte string that is signed. See docs/security/peer-binding.md.
func (b PeerBinding) Message() []byte {
	return SignedFields([]byte(LabelPeerBinding), []byte(b.Role), b.SessionID[:], b.SignerDeviceID[:], b.PeerDeviceID[:],
		CapabilityHash(b.Capabilities), u64(b.PolicyRevision), u64(b.GrantExpiry), b.DTLSFingerprint, b.SignerNonce, b.PeerNonce)
}

// VerifySignature checks an r||s signature (64 bytes, base64url) over SHA-256 of message.
func VerifySignature(key *ecdsa.PublicKey, message []byte, signature string) bool {
	raw, err := b64.DecodeString(signature)
	if err != nil || len(raw) != 64 {
		return false
	}
	r, s := new(big.Int).SetBytes(raw[:32]), new(big.Int).SetBytes(raw[32:])
	digest := sha256.Sum256(message)
	return ecdsa.Verify(key, digest[:], r, s)
}

// Encode and Decode are the base64url form used for keys, nonces and signatures on the wire.
func Encode(b []byte) string          { return b64.EncodeToString(b) }
func Decode(s string) ([]byte, error) { return b64.DecodeString(s) }
