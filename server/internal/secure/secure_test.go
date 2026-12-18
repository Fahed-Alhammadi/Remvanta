package secure

import (
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"testing"
	"time"
)

var fastParams = PasswordParams{MemoryKiB: 64, Time: 1, Threads: 1}

func TestPassword(t *testing.T) {
	hash := HashPassword("correct horse battery", fastParams)
	if !VerifyPassword("correct horse battery", hash) {
		t.Fatal("right password refused")
	}
	if VerifyPassword("correct horse batterz", hash) {
		t.Fatal("wrong password accepted")
	}
	if HashPassword("correct horse battery", fastParams) == hash {
		t.Fatal("two hashes of one password are identical: salt is not random")
	}
	for _, bad := range []string{"", "plain", "$argon2id$v=19$m=99999999,t=3,p=2$AAAA$AAAA", "$argon2i$v=19$m=64,t=1,p=1$AAAA$AAAA"} {
		if VerifyPassword("x", bad) {
			t.Fatalf("malformed hash accepted: %q", bad)
		}
	}
}

// RFC 6238 appendix B, SHA-1 rows, truncated to six digits.
func TestTOTPVectors(t *testing.T) {
	secret := b32.EncodeToString([]byte("12345678901234567890"))
	for unix, want := range map[int64]string{59: "287082", 1111111109: "081804", 1111111111: "050471", 1234567890: "005924", 2000000000: "279037", 20000000000: "353130"} {
		got, err := TOTPCode(secret, time.Unix(unix, 0))
		if err != nil || got != want {
			t.Errorf("time %d: got %s want %s (%v)", unix, got, want, err)
		}
	}
}

func TestTOTPReplay(t *testing.T) {
	secret := NewTOTPSecret()
	now := time.Unix(1_800_000_000, 0)
	code, _ := TOTPCode(secret, now)
	step, ok := VerifyTOTP(secret, code, now, 0)
	if !ok {
		t.Fatal("current code refused")
	}
	if _, ok := VerifyTOTP(secret, code, now, step); ok {
		t.Fatal("the same code was accepted twice")
	}
	if _, ok := VerifyTOTP(secret, code, now.Add(90*time.Second), 0); ok {
		t.Fatal("a code three steps old was accepted")
	}
	if _, ok := VerifyTOTP(secret, code, now.Add(30*time.Second), 0); !ok {
		t.Fatal("a code one step old was refused")
	}
}

func TestSealer(t *testing.T) {
	s, err := NewSealer(RandomBytes(32))
	if err != nil {
		t.Fatal(err)
	}
	sealed := s.Seal("totp", []byte("seed"))
	if got, err := s.Open("totp", sealed); err != nil || string(got) != "seed" {
		t.Fatalf("round trip failed: %q %v", got, err)
	}
	if _, err := s.Open("other", sealed); err == nil {
		t.Fatal("a value sealed for one purpose opened as another")
	}
	sealed[len(sealed)-1] ^= 1
	if _, err := s.Open("totp", sealed); err == nil {
		t.Fatal("a modified value opened")
	}
}

func TestSignedFieldsVector(t *testing.T) {
	got := hex.EncodeToString(SignedFields([]byte("ab"), nil, []byte{0xff}))
	if want := "0000000261620000000000000001ff"; got != want {
		t.Fatalf("got %s want %s", got, want)
	}
	// Length prefixes are what make these two different.
	if string(SignedFields([]byte("a"), []byte("bc"))) == string(SignedFields([]byte("ab"), []byte("c"))) {
		t.Fatal("field boundaries are ambiguous")
	}
}

func sign(t *testing.T, key *ecdsa.PrivateKey, message []byte) string {
	t.Helper()
	digest := sha256.Sum256(message)
	r, s, err := ecdsa.Sign(rand.Reader, key, digest[:])
	if err != nil {
		t.Fatal(err)
	}
	sig := make([]byte, 64)
	r.FillBytes(sig[:32])
	s.FillBytes(sig[32:])
	return Encode(sig)
}

func TestDeviceKey(t *testing.T) {
	key, _ := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	raw, _ := key.PublicKey.Bytes()
	pub, parsed, err := ParsePublicKey(Encode(raw))
	if err != nil || string(parsed) != string(raw) {
		t.Fatalf("parse: %v", err)
	}
	nonce := RandomBytes(32)
	message := EnrollMessage("abcd-efgh-2345-qrst-uvwx", nonce, raw)
	sig := sign(t, key, message)
	if !VerifySignature(pub, message, sig) {
		t.Fatal("valid signature refused")
	}
	if !VerifySignature(pub, EnrollMessage("ABCDEFGH2345QRSTUVWX", nonce, raw), sig) {
		t.Fatal("the code's spelling changed the signed message")
	}
	if VerifySignature(pub, EnrollMessage("abcd-efgh-2345-qrst-uvwy", nonce, raw), sig) {
		t.Fatal("signature accepted for another code")
	}
	if VerifySignature(pub, DeviceAuthMessage([16]byte{1}, nonce), sig) {
		t.Fatal("signature accepted for another purpose")
	}
	other, _ := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if VerifySignature(&other.PublicKey, message, sig) {
		t.Fatal("signature accepted for another key")
	}
	if code := VerificationCode(raw); len(code) != 24 {
		t.Fatalf("verification code has the wrong shape: %s", code)
	}
	for _, bad := range []string{"", Encode(raw[:64]), Encode(append([]byte{0x04}, make([]byte, 64)...)), Encode(append([]byte{0x02}, raw[1:]...))} {
		if _, _, err := ParsePublicKey(bad); err == nil {
			t.Fatalf("bad public key accepted: %q", bad)
		}
	}
}

func TestCodes(t *testing.T) {
	a, b := NewCode(), NewCode()
	if a == b || len(a) != 24 || NormalizeCode(" "+a+" ") != NormalizeCode(a) {
		t.Fatalf("codes: %s %s", a, b)
	}
}
