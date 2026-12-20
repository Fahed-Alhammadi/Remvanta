package api

import (
	"strings"
	"testing"
)

// endMetadata is the metadata of the audit line that closed a session.
func (w *world) endMetadata(id string) map[string]any {
	w.hn.t.Helper()
	for _, item := range w.owner.do("GET", "/audit?limit=100", nil, 200).body["items"].([]any) {
		e := item.(map[string]any)
		if e["session_id"] == id && strings.HasPrefix(e["event"].(string), "session.") && e["metadata"].(map[string]any)["reason"] != nil {
			return e["metadata"].(map[string]any)
		}
	}
	w.hn.t.Fatal("no audit line for the end of the session")
	return nil
}

func TestEndDetailIsStoredAndSentToThePeer(t *testing.T) {
	w := newWorld(t)
	id := w.connected()
	w.host.send("session.end", id, map[string]any{"detail": "capture_failed"})
	for _, e := range []*endpoint{w.host, w.ctrl} {
		if m := e.expect("session.ended"); m.Payload["reason"] != "ended_by_host" || m.Payload["detail"] != "capture_failed" {
			t.Fatalf("session.ended carried %v", m.Payload)
		}
	}
	if s := w.state(id); s["end_reason"] != "ended_by_host" || s["end_detail"] != "capture_failed" {
		t.Fatalf("the session shows %v / %v", s["end_reason"], s["end_detail"])
	}
	if m := w.endMetadata(id); m["detail"] != "capture_failed" {
		t.Fatalf("the audit line holds %v", m)
	}
}

func TestEndWithoutDetailStillEnds(t *testing.T) {
	for name, payload := range map[string]any{"empty object": map[string]any{}, "no payload": nil, "empty detail": map[string]any{"detail": ""}} {
		w := newWorld(t)
		id := w.connected()
		w.ctrl.send("session.end", id, payload)
		if m := w.host.expect("session.ended"); m.Payload["reason"] != "ended_by_controller" || m.Payload["detail"] != nil {
			t.Fatalf("%s: session.ended carried %v", name, m.Payload)
		}
		if s := w.state(id); s["state"] != "ENDED" || s["end_detail"] != nil {
			t.Fatalf("%s: the session shows %v", name, s)
		}
		if _, there := w.endMetadata(id)["detail"]; there {
			t.Fatalf("%s: the audit line has a detail", name)
		}
	}
}

func TestUnlistedEndDetailBecomesUnknown(t *testing.T) {
	for name, payload := range map[string]any{
		"unlisted word": map[string]any{"detail": "x"},
		"very long":     map[string]any{"detail": strings.Repeat("a", 10000)},
		"a number":      map[string]any{"detail": 7},
		"an object":     map[string]any{"detail": map[string]any{"a": "b"}},
		"not an object": "capture_failed",
	} {
		w := newWorld(t)
		id := w.connected()
		w.host.send("session.end", id, payload)
		if m := w.ctrl.expect("session.ended"); m.Payload["reason"] != "ended_by_host" || m.Payload["detail"] != "unknown" {
			t.Fatalf("%s: session.ended carried %v", name, m.Payload)
		}
		if s := w.state(id); s["end_detail"] != "unknown" {
			t.Fatalf("%s: the session shows %v", name, s["end_detail"])
		}
	}
}

func TestTheFirstEndWins(t *testing.T) {
	w := newWorld(t)
	id := w.connected()
	w.host.send("session.end", id, map[string]any{"detail": "capture_failed"})
	// The two ends use two connections, so wait until the host's end has arrived: only
	// then is the controller's the second one.
	w.ctrl.expect("session.ended")
	w.ctrl.send("session.end", id, map[string]any{"detail": "connection_failed"})
	w.ctrl.quiet() // the second end is neither an error nor a second ending
	if s := w.state(id); s["end_reason"] != "ended_by_host" || s["end_detail"] != "capture_failed" {
		t.Fatalf("the session shows %v / %v", s["end_reason"], s["end_detail"])
	}
}

func TestADetailIsIgnoredBeforeAGrant(t *testing.T) {
	w := newWorld(t)
	id := w.request("view")
	w.host.send("session.end", id, map[string]any{"detail": "capture_failed"})
	if m := w.ctrl.expect("session.ended"); m.Payload["reason"] != "declined_by_host" || m.Payload["detail"] != nil {
		t.Fatalf("session.ended carried %v", m.Payload)
	}
	if s := w.state(id); s["end_detail"] != nil {
		t.Fatalf("the session shows %v", s["end_detail"])
	}
}
