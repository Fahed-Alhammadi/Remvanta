// remvanta-updatesign signs the Windows and Linux builds of a release and writes the
// feed file the apps read (docs/adr/0010). A release tool: it is not in the image.
//
//	remvanta-updatesign public -key KEY.pem
//	    prints the public half the way the apps hold it (32 bytes, base64)
//
//	remvanta-updatesign sparkle-key -key KEY.pem
//	    prints the private key the way Sparkle's generate_appcast reads it (the 32-byte seed,
//	    base64), for `generate_appcast --ed-key-file -`. Pipe it; never save or show it.
//
//	remvanta-updatesign sign -key KEY.pem -public BASE64 -version 0.2.0 [-notes TEXT] -out latest.json \
//	    linux-x86_64,appimage,URL,FILE [windows-x86_64,nsis,URL,FILE] [darwin-aarch64,app,URL,FILE]
//	    signs each FILE and writes the feed. -public is the key the apps hold: a private key
//	    that does not fit it is refused, because the apps would refuse its updates.
//
// The key is an Ed25519 key in PKCS#8 PEM. Signatures are in minisign's form (prehashed),
// which is what the updater in the core checks. The key id is the first 8 bytes of the
// SHA-256 of the public key.
package main

import (
	"crypto/ed25519"
	"crypto/sha256"
	"crypto/x509"
	"encoding/base64"
	"encoding/json"
	"encoding/pem"
	"errors"
	"flag"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"time"

	"golang.org/x/crypto/blake2b"
)

func main() {
	if err := run(os.Args[1:]); err != nil {
		fmt.Fprintln(os.Stderr, "remvanta-updatesign:", err)
		os.Exit(1)
	}
}

func run(args []string) error {
	if len(args) == 0 {
		return errors.New("an action is required: public, sparkle-key or sign")
	}
	switch args[0] {
	case "public":
		flags := flag.NewFlagSet("public", flag.ContinueOnError)
		keyPath := flags.String("key", "", "the Ed25519 private key (PKCS#8 PEM)")
		if err := flags.Parse(args[1:]); err != nil {
			return err
		}
		key, err := readKey(*keyPath)
		if err != nil {
			return err
		}
		fmt.Println(base64.StdEncoding.EncodeToString(key.Public().(ed25519.PublicKey)))
		return nil
	case "sparkle-key":
		flags := flag.NewFlagSet("sparkle-key", flag.ContinueOnError)
		keyPath := flags.String("key", "", "the Ed25519 private key (PKCS#8 PEM)")
		if err := flags.Parse(args[1:]); err != nil {
			return err
		}
		key, err := readKey(*keyPath)
		if err != nil {
			return err
		}
		fmt.Println(base64.StdEncoding.EncodeToString(key.Seed()))
		return nil
	case "sign":
		return sign(args[1:])
	}
	return fmt.Errorf("unknown action %q", args[0])
}

func readKey(path string) (ed25519.PrivateKey, error) {
	if path == "" {
		return nil, errors.New("-key is required")
	}
	raw, err := os.ReadFile(path)
	if err != nil {
		return nil, fmt.Errorf("read the key: %w", err)
	}
	block, _ := pem.Decode(raw)
	if block == nil {
		return nil, errors.New("the key file is not PEM")
	}
	parsed, err := x509.ParsePKCS8PrivateKey(block.Bytes)
	if err != nil {
		return nil, errors.New("the key is not a PKCS#8 private key")
	}
	key, ok := parsed.(ed25519.PrivateKey)
	if !ok {
		return nil, errors.New("the key is not an Ed25519 key")
	}
	return key, nil
}

type platform struct {
	URL       string `json:"url"`
	Signature string `json:"signature"`
	Format    string `json:"format"`
}

type feed struct {
	Version   string              `json:"version"`
	Notes     string              `json:"notes"`
	PubDate   string              `json:"pub_date"`
	Platforms map[string]platform `json:"platforms"`
}

func sign(args []string) error {
	flags := flag.NewFlagSet("sign", flag.ContinueOnError)
	keyPath := flags.String("key", "", "the Ed25519 private key (PKCS#8 PEM)")
	public := flags.String("public", "", "the public key the apps hold (32 bytes, base64)")
	version := flags.String("version", "", "the version of this release, like 0.2.0")
	notes := flags.String("notes", "", "what is new, shown in the app")
	out := flags.String("out", "", "where to write the feed (latest.json)")
	if err := flags.Parse(args); err != nil {
		return err
	}
	if *version == "" || *out == "" || *public == "" || flags.NArg() == 0 {
		return errors.New("sign needs -key, -public, -version, -out and at least one TARGET,FORMAT,URL,FILE")
	}
	key, err := readKey(*keyPath)
	if err != nil {
		return err
	}
	if own := base64.StdEncoding.EncodeToString(key.Public().(ed25519.PublicKey)); own != strings.TrimSpace(*public) {
		return errors.New("this private key does not fit the public key in the apps: they would refuse the update")
	}
	result := feed{Version: *version, Notes: *notes, PubDate: time.Now().UTC().Format(time.RFC3339), Platforms: map[string]platform{}}
	for _, item := range flags.Args() {
		parts := strings.SplitN(item, ",", 4)
		if len(parts) != 4 {
			return fmt.Errorf("%q is not TARGET,FORMAT,URL,FILE", item)
		}
		target, format, url, file := parts[0], parts[1], parts[2], parts[3]
		// What an app can put in its own place: an AppImage (Linux), the installer (Windows),
		// the app bundle as a .tar.gz (Mac).
		if format != "appimage" && format != "nsis" && format != "app" {
			return fmt.Errorf("format %q: only appimage, nsis and app are used", format)
		}
		if !strings.HasPrefix(url, "https://") && !strings.HasPrefix(url, "http://127.0.0.1") && !strings.HasPrefix(url, "http://localhost") {
			return fmt.Errorf("%s: the address must be https", target)
		}
		content, err := os.ReadFile(file)
		if err != nil {
			return fmt.Errorf("read %s: %w", file, err)
		}
		result.Platforms[target] = platform{URL: url, Signature: signature(key, content, filepath.Base(file)), Format: format}
	}
	body, err := json.MarshalIndent(result, "", "  ")
	if err != nil {
		return err
	}
	return os.WriteFile(*out, append(body, '\n'), 0o644)
}

// signature gives minisign's signature file for content, in base64 once more, which is
// how the feed carries it.
func signature(key ed25519.PrivateKey, content []byte, name string) string {
	public := key.Public().(ed25519.PublicKey)
	id := sha256.Sum256(public)
	hash := blake2b.Sum512(content)
	sig := ed25519.Sign(key, hash[:])
	// "ED": the signature is over the BLAKE2b-512 hash of the file, not the file itself.
	packed := append(append([]byte("ED"), id[:8]...), sig...)
	trusted := fmt.Sprintf("timestamp:%d\tfile:%s", time.Now().Unix(), name)
	global := ed25519.Sign(key, append(append([]byte{}, sig...), []byte(trusted)...))
	text := "untrusted comment: signature from the Remvanta update key\n" +
		base64.StdEncoding.EncodeToString(packed) + "\n" +
		"trusted comment: " + trusted + "\n" +
		base64.StdEncoding.EncodeToString(global) + "\n"
	return base64.StdEncoding.EncodeToString([]byte(text))
}
