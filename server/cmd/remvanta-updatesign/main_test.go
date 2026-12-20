package main

import (
	"crypto/ed25519"
	"crypto/rand"
	"crypto/x509"
	"encoding/base64"
	"encoding/json"
	"encoding/pem"
	"os"
	"path/filepath"
	"testing"
)

// A throwaway key in a file, and its public half as the apps hold it.
func testKey(t *testing.T) (path, public string) {
	t.Helper()
	pub, private, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	der, err := x509.MarshalPKCS8PrivateKey(private)
	if err != nil {
		t.Fatal(err)
	}
	path = filepath.Join(t.TempDir(), "key.pem")
	if err := os.WriteFile(path, pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: der}), 0o600); err != nil {
		t.Fatal(err)
	}
	return path, base64.StdEncoding.EncodeToString(pub)
}

func TestTheFeedCarriesTheMacAppNextToTheOthers(t *testing.T) {
	key, public := testKey(t)
	dir := t.TempDir()
	file := filepath.Join(dir, "Remvanta.app.tar.gz")
	if err := os.WriteFile(file, []byte("an app"), 0o644); err != nil {
		t.Fatal(err)
	}
	out := filepath.Join(dir, "latest.json")
	err := sign([]string{"-key", key, "-public", public, "-version", "0.4.0", "-out", out,
		"darwin-aarch64,app,https://example.com/Remvanta.app.tar.gz," + file,
		"linux-x86_64,appimage,https://example.com/a.AppImage," + file,
		"windows-x86_64,nsis,https://example.com/setup.exe," + file})
	if err != nil {
		t.Fatalf("sign: %v", err)
	}
	body, err := os.ReadFile(out)
	if err != nil {
		t.Fatal(err)
	}
	var got feed
	if err := json.Unmarshal(body, &got); err != nil {
		t.Fatal(err)
	}
	mac := got.Platforms["darwin-aarch64"]
	if mac.Format != "app" || mac.URL != "https://example.com/Remvanta.app.tar.gz" || mac.Signature == "" {
		t.Fatalf("the Mac entry is %+v", mac)
	}
	if len(got.Platforms) != 3 {
		t.Fatalf("%d entries, want 3", len(got.Platforms))
	}
}

func TestAKindOfFileNoAppInstallsIsRefused(t *testing.T) {
	key, public := testKey(t)
	dir := t.TempDir()
	file := filepath.Join(dir, "x.deb")
	if err := os.WriteFile(file, []byte("x"), 0o644); err != nil {
		t.Fatal(err)
	}
	err := sign([]string{"-key", key, "-public", public, "-version", "0.4.0", "-out", filepath.Join(dir, "latest.json"),
		"linux-x86_64,deb,https://example.com/x.deb," + file})
	if err == nil {
		t.Fatal("a .deb was signed into the feed")
	}
}
