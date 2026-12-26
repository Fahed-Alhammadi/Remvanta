package secure

import (
	"encoding/hex"
	"encoding/json"
	"os"
	"testing"
)

// The core's test in core/crates/protocol/tests/join.rs reads the same file.
func TestJoinVectors(t *testing.T) {
	raw, err := os.ReadFile("../../../contracts/vectors/join-messages.json")
	if err != nil {
		t.Fatal(err)
	}
	v := map[string]string{}
	if err := json.Unmarshal(raw, &v); err != nil {
		t.Fatal(err)
	}
	key, err := Decode(v["device_public_key_base64url"])
	if err != nil {
		t.Fatal(err)
	}
	nonce, secret := unhex(t, v["nonce_hex"]), unhex(t, v["secret_hex"])
	if got := hex.EncodeToString(JoinCommitment(key, secret)); got != v["commitment_hex"] {
		t.Fatalf("commitment %s", got)
	}
	if got := hex.EncodeToString(JoinMessage(id16(t, v["request_id_hex"]), nonce, secret, key)); got != v["message_hex"] {
		t.Fatalf("message %s", got)
	}
	if got := JoinCode(unhex(t, v["server_signing_key_hex"]), key, secret, nonce); got != v["code"] {
		t.Fatalf("code %s", got)
	}
}
