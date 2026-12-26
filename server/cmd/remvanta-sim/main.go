// Command remvanta-sim is a development tool: a simulated device. It is not part of the
// image and it shows no screen. It enrolls with a real key, stays connected, sends
// heartbeats, and can approve session requests, so the server and the console can be tried
// before the desktop apps exist.
//
//	remvanta-sim -server http://127.0.0.1:8080 -state /tmp/sim/office -code ABCD-... -name "Office PC" -platform windows -approve
//
// The first run needs -code and enrolls. Later runs with the same -state reuse the key.
// The current device token is written to <state>/token for scripts that play the controller.
package main

import (
	"bytes"
	"context"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/sha256"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"log"
	"net/http"
	"os"
	"os/signal"
	"path/filepath"
	"strings"
	"syscall"
	"time"

	"github.com/coder/websocket"
	"github.com/google/uuid"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/secure"
)

type sim struct {
	server string
	key    *ecdsa.PrivateKey
	id     string
	token  string
	state  string
	beat   map[string]any
}

func main() {
	server := flag.String("server", "http://127.0.0.1:8080", "server address")
	state := flag.String("state", "", "folder for this device's key and id (required)")
	code := flag.String("code", "", "enrollment code, for the first run")
	ask := flag.Bool("ask", false, "ask to be added instead of using a code; writes <state>/code and waits for the answer")
	name := flag.String("name", "Simulated device", "device name")
	platform := flag.String("platform", "macos", "macos, windows or linux")
	osVersion := flag.String("os", "", "operating system version to report")
	caps := flag.String("capabilities", "view,control,clipboard", "what the device says it supports")
	screen := flag.String("screen", "granted", "screen permission to report: granted, denied or unknown")
	approve := flag.Bool("approve", false, "approve every session request, with everything offered")
	connected := flag.String("route", "direct", "route to report once a session is granted: direct, relay or none")
	enrollOnly := flag.Bool("enroll-only", false, "enroll and exit, so the device shows as offline")
	version := flag.String("version", "0.0.0-sim", "app version to report; from 0.3.0 on a browser may control the device")
	unattended := flag.Bool("unattended", false, "report that people may connect when nobody is there")
	flag.Parse()
	if *state == "" {
		log.Fatal("-state is required")
	}
	s := &sim{server: strings.TrimRight(*server, "/"), state: *state, beat: map[string]any{
		"agent_version": *version, "os_version": *osVersion, "capabilities": strings.Split(*caps, ","), "unattended_enabled": *unattended,
		"readiness": map[string]any{"screen": *screen, "control": "granted", "audio": "unknown", "note": "simulated"}}}
	if err := os.MkdirAll(*state, 0o700); err != nil {
		log.Fatal(err)
	}
	if err := s.load(*code, *ask, *name, *platform, *osVersion, *version); err != nil {
		log.Fatal(err)
	}
	if *enrollOnly {
		return
	}
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	for ctx.Err() == nil {
		if err := s.run(ctx, *approve, *connected); err != nil && ctx.Err() == nil {
			log.Printf("%s: %v; trying again", *name, err)
			select {
			case <-ctx.Done():
			case <-time.After(2 * time.Second):
			}
		}
	}
}

func (s *sim) call(method, path string, body, out any) error {
	raw, _ := json.Marshal(body)
	req, err := http.NewRequest(method, s.server+"/api/v1"+path, bytes.NewReader(raw))
	if err != nil {
		return err
	}
	req.Header.Set("Content-Type", "application/json")
	if s.token != "" {
		req.Header.Set("Authorization", "Bearer "+s.token)
	}
	res, err := http.DefaultClient.Do(req)
	if err != nil {
		return err
	}
	defer res.Body.Close()
	data, _ := io.ReadAll(io.LimitReader(res.Body, 1<<20))
	if res.StatusCode >= 300 {
		return fmt.Errorf("%s %s: %d %s", method, path, res.StatusCode, data)
	}
	if out != nil {
		return json.Unmarshal(data, out)
	}
	return nil
}

func (s *sim) sign(message []byte) string {
	digest := sha256.Sum256(message)
	r, v, err := ecdsa.Sign(rand.Reader, s.key, digest[:])
	if err != nil {
		log.Fatal(err)
	}
	sig := make([]byte, 64)
	r.FillBytes(sig[:32])
	v.FillBytes(sig[32:])
	return secure.Encode(sig)
}

func (s *sim) challenge() (string, []byte, error) {
	var c struct {
		ID    string `json:"challenge_id"`
		Nonce string `json:"nonce"`
	}
	if err := s.call("POST", "/agent/challenge", map[string]any{}, &c); err != nil {
		return "", nil, err
	}
	nonce, err := secure.Decode(c.Nonce)
	return c.ID, nonce, err
}

// load reads the device's key and id, or makes a key and enrolls.
func (s *sim) load(code string, ask bool, name, platform, osVersion, version string) error {
	keyFile, idFile := filepath.Join(s.state, "device.key"), filepath.Join(s.state, "device.id")
	if raw, err := os.ReadFile(keyFile); err == nil {
		if s.key, err = ecdsa.ParseRawPrivateKey(elliptic.P256(), raw); err != nil {
			return err
		}
		id, err := os.ReadFile(idFile)
		s.id = strings.TrimSpace(string(id))
		return err
	}
	if code == "" && !ask {
		return fmt.Errorf("no key in %s yet: give -code to enroll", s.state)
	}
	var err error
	if s.key, err = ecdsa.GenerateKey(elliptic.P256(), rand.Reader); err != nil {
		return err
	}
	pub, err := s.key.PublicKey.Bytes()
	if err != nil {
		return err
	}
	if ask {
		if err := s.ask(pub, name, platform, osVersion, version); err != nil {
			return err
		}
		return s.keep(keyFile, idFile)
	}
	challenge, nonce, err := s.challenge()
	if err != nil {
		return err
	}
	var enrolled struct {
		Device struct {
			ID string `json:"id"`
		} `json:"device"`
	}
	if err := s.call("POST", "/agent/enroll", map[string]any{"challenge_id": challenge, "enrollment_code": code, "name": name,
		"platform": platform, "os_version": osVersion, "agent_version": version, "public_key": secure.Encode(pub),
		"key_protection": "software", "proof": s.sign(secure.EnrollMessage(code, nonce, pub))}, &enrolled); err != nil {
		return err
	}
	s.id = enrolled.Device.ID
	return s.keep(keyFile, idFile)
}

func (s *sim) keep(keyFile, idFile string) error {
	raw, err := s.key.Bytes()
	if err != nil {
		return err
	}
	if err := os.WriteFile(keyFile, raw, 0o600); err != nil {
		return err
	}
	return os.WriteFile(idFile, []byte(s.id+"\n"), 0o600)
}

// ask is what the app does when a person types the server's address: it asks, shows the code
// and waits until someone accepts it in the console.
func (s *sim) ask(pub []byte, name, platform, osVersion, version string) error {
	var info struct {
		Key string `json:"signing_key"`
	}
	if err := s.call("GET", "/server/info", nil, &info); err != nil {
		return err
	}
	serverKey, err := secure.Decode(info.Key)
	if err != nil {
		return err
	}
	secret := secure.RandomBytes(32)
	var kept struct {
		ID    uuid.UUID `json:"id"`
		Nonce string    `json:"nonce"`
	}
	if err := s.call("POST", "/agent/join", map[string]any{"commitment": secure.Encode(secure.JoinCommitment(pub, secret)), "name": name,
		"platform": platform, "os_version": osVersion, "agent_version": version, "public_key": secure.Encode(pub), "key_protection": "software"}, &kept); err != nil {
		return err
	}
	nonce, err := secure.Decode(kept.Nonce)
	if err != nil {
		return err
	}
	if err := os.WriteFile(filepath.Join(s.state, "code"), []byte(secure.JoinCode(serverKey, pub, secret, nonce)), 0o600); err != nil {
		return err
	}
	proof := s.sign(secure.JoinMessage(kept.ID, nonce, secret, pub))
	for {
		var answer struct {
			State  string `json:"state"`
			Device struct {
				ID string `json:"id"`
			} `json:"device"`
		}
		if err := s.call("POST", "/agent/join/"+kept.ID.String(), map[string]any{"secret": secure.Encode(secret), "proof": proof}, &answer); err != nil {
			return err
		}
		switch answer.State {
		case "accepted":
			s.id = answer.Device.ID
			return nil
		case "rejected":
			return fmt.Errorf("rejected")
		}
		time.Sleep(time.Second)
	}
}

func (s *sim) signIn() error {
	challenge, nonce, err := s.challenge()
	if err != nil {
		return err
	}
	var t struct {
		Token string `json:"token"`
	}
	s.token = ""
	if err := s.call("POST", "/agent/auth", map[string]any{"challenge_id": challenge, "device_id": s.id,
		"signature": s.sign(secure.DeviceAuthMessage(uuid.MustParse(s.id), nonce))}, &t); err != nil {
		return err
	}
	s.token = t.Token
	return os.WriteFile(filepath.Join(s.state, "token"), []byte(t.Token+"\n"), 0o600)
}

// run signs in, connects to signaling and serves until the connection or the token ends.
func (s *sim) run(ctx context.Context, approve bool, route string) error {
	if err := s.signIn(); err != nil {
		return err
	}
	if err := s.call("POST", "/agent/heartbeat", s.beat, nil); err != nil {
		return err
	}
	ws, _, err := websocket.Dial(ctx, "ws"+strings.TrimPrefix(s.server, "http")+"/ws/v1",
		&websocket.DialOptions{HTTPHeader: http.Header{"Authorization": {"Bearer " + s.token}}})
	if err != nil {
		return err
	}
	defer ws.CloseNow()                                    //nolint:errcheck
	ctx, cancel := context.WithTimeout(ctx, 8*time.Minute) // the token lasts ten; come back with a new one
	defer cancel()
	send := func(typ, session string, payload any) {
		raw, _ := json.Marshal(map[string]any{"v": 1, "type": typ, "session_id": session, "message_id": uuid.NewString(), "payload": payload})
		ws.Write(ctx, websocket.MessageText, raw) //nolint:errcheck
	}
	live := map[string]bool{}
	incoming := make(chan map[string]any)
	failed := make(chan error, 1)
	go func() {
		for {
			_, data, err := ws.Read(ctx)
			if err != nil {
				failed <- err
				return
			}
			var m map[string]any
			if json.Unmarshal(data, &m) == nil {
				incoming <- m
			}
		}
	}()
	heartbeat, lease := time.NewTicker(15*time.Second), time.NewTicker(10*time.Second)
	defer heartbeat.Stop()
	defer lease.Stop()
	for {
		select {
		case err := <-failed:
			if ctx.Err() != nil {
				return nil
			}
			return err
		case <-heartbeat.C:
			if err := s.call("POST", "/agent/heartbeat", s.beat, nil); err != nil {
				return err
			}
		case <-lease.C:
			for id := range live {
				send("lease.renew", id, map[string]any{})
			}
		case m := <-incoming:
			id, _ := m["session_id"].(string)
			payload, _ := m["payload"].(map[string]any)
			switch m["type"] {
			case "session.requested":
				log.Printf("session %s requested: %v", id, payload["requested_capabilities"])
				if approve {
					send("session.decision", id, map[string]any{"approve": true, "capabilities": payload["requested_capabilities"]})
				}
			case "session.authorized":
				live[id] = true
				// The controller opens the exchange, as a real app would. No media follows:
				// both ends only tell the server that they are connected.
				if payload["role"] == "controller" {
					send("rtc.hello", id, map[string]any{"nonce": secure.Encode(secure.RandomBytes(32))})
					if route != "none" {
						send("rtc.state", id, map[string]any{"state": "connected", "route": route})
					}
				}
			case "rtc.hello":
				if route != "none" {
					send("rtc.state", id, map[string]any{"state": "connected", "route": route})
				}
			case "session.ended", "session.revoked":
				delete(live, id)
				log.Printf("session %s: %v", id, payload["reason"])
			}
		}
	}
}
