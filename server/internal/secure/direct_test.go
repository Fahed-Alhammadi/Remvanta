package secure

import (
	"encoding/hex"
	"encoding/json"
	"os"
	"testing"
)

// The messages two apps sign when they connect without a server. The server never makes or
// reads them. This is the second, independent implementation that checks the vectors the
// Rust core is built against (docs/adr/0005, condition 2).
func TestDirectVectors(t *testing.T) {
	raw, err := os.ReadFile("../../../contracts/vectors/direct-messages.json")
	if err != nil {
		t.Fatal(err)
	}
	type signed struct {
		Message   string `json:"message_hex"`
		Signature string `json:"signature_base64url"`
	}
	var v struct {
		Key       string `json:"device_public_key_base64url"`
		Host      string `json:"host_device_id_hex"`
		Caller    string `json:"caller_device_id_hex"`
		OnServer  string `json:"on_server_device_id_hex"`
		Handshake string `json:"handshake_hash_hex"`
		NewKey    string `json:"new_public_key_base64url"`
		HostSaid  signed `json:"host"`
		CallSaid  signed `json:"caller"`
		Replaced  signed `json:"replaced"`
		Server    signed `json:"server"`
	}
	if err := json.Unmarshal(raw, &v); err != nil {
		t.Fatal(err)
	}
	unhex := func(s string) []byte {
		b, err := hex.DecodeString(s)
		if err != nil {
			t.Fatal(err)
		}
		return b
	}
	key, _, err := ParsePublicKey(v.Key)
	if err != nil {
		t.Fatal(err)
	}
	newKey, err := Decode(v.NewKey)
	if err != nil {
		t.Fatal(err)
	}
	label := []byte("remvanta/direct/v1")
	host, caller, handshake := unhex(v.Host), unhex(v.Caller), unhex(v.Handshake)
	for name, c := range map[string]struct {
		built []byte
		want  signed
	}{
		"host":     {SignedFields(label, []byte("host"), handshake, host), v.HostSaid},
		"caller":   {SignedFields(label, []byte("caller"), handshake, caller, host), v.CallSaid},
		"replaced": {SignedFields(label, []byte("replaced"), host, newKey), v.Replaced},
		"server":   {SignedFields(label, []byte("server"), handshake, host, unhex(v.OnServer)), v.Server},
	} {
		if hex.EncodeToString(c.built) != c.want.Message {
			t.Errorf("%s: the bytes differ", name)
		}
		if !VerifySignature(key, c.built, c.want.Signature) {
			t.Errorf("%s: the signature does not verify", name)
		}
	}
}
