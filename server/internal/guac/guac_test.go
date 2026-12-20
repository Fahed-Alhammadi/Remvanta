package guac

import (
	"errors"
	"io"
	"net"
	"reflect"
	"strings"
	"testing"
	"testing/iotest"
)

func TestEncodeCountsCharactersNotBytes(t *testing.T) {
	if got, want := Encode("size", "1024", "768"), "4.size,4.1024,3.768;"; got != want {
		t.Fatalf("got %q, want %q", got, want)
	}
	if got, want := Encode("name", "héllo"), "4.name,5.héllo;"; got != want {
		t.Fatalf("got %q, want %q", got, want)
	}
	// A character outside the basic plane counts once: guacd and guacamole-common-js (since
	// 1.5.0) both count code points.
	if got, want := Encode("name", "a😀b"), "4.name,3.a😀b;"; got != want {
		t.Fatalf("got %q, want %q", got, want)
	}
	if got, want := Encode(""), "0.;"; got != want {
		t.Fatalf("got %q, want %q", got, want)
	}
}

func TestDecodeRoundTrip(t *testing.T) {
	for _, parts := range [][]string{
		{"size", "1024", "768"},
		{"key", "a;b,c.d", ""},
		{"name", "héllo", "a😀b"},
		{"", "ping", "1700000000000"},
	} {
		got, err := Decode(Encode(parts...))
		if err != nil || !reflect.DeepEqual(got, parts) {
			t.Fatalf("%q: got %q, %v", parts, got, err)
		}
	}
}

func TestDecodeRefusesWhatIsNotAnInstruction(t *testing.T) {
	for _, bad := range []string{"", "4.size", "4.size,", "9.size;", "x.size;", "4size;", "4.size;4.more;", "-1.a;", "4.size,3.76;"} {
		if got, err := Decode(bad); err == nil {
			t.Fatalf("%q was accepted as %q", bad, got)
		}
	}
}

func TestReaderSplitsAStream(t *testing.T) {
	stream := Encode("sync", "12") + Encode("name", "a;b") + Encode("nop")
	for name, r := range map[string]io.Reader{
		"at once":       strings.NewReader(stream),
		"byte by byte":  iotest.OneByteReader(strings.NewReader(stream)),
		"half at first": iotest.HalfReader(strings.NewReader(stream)),
	} {
		reader := NewReader(r, 1024)
		var got [][]string
		var raws []string
		for {
			raw, parts, err := reader.Next()
			if err == io.EOF {
				break
			} else if err != nil {
				t.Fatalf("%s: %v", name, err)
			}
			got, raws = append(got, parts), append(raws, raw)
		}
		want := [][]string{{"sync", "12"}, {"name", "a;b"}, {"nop"}}
		if !reflect.DeepEqual(got, want) {
			t.Fatalf("%s: got %q", name, got)
		}
		if strings.Join(raws, "") != stream {
			t.Fatalf("%s: the raw text was changed: %q", name, raws)
		}
	}
}

func TestReaderRefusesAnInstructionOverTheLimit(t *testing.T) {
	reader := NewReader(strings.NewReader(Encode("blob", strings.Repeat("x", 200))), 64)
	if _, _, err := reader.Next(); err == nil || err == io.EOF {
		t.Fatalf("got %v", err)
	}
	// A stream that ends in the middle of an instruction is an error, not a clean end.
	reader = NewReader(strings.NewReader("4.sync,2.1"), 64)
	if _, _, err := reader.Next(); err == nil || err == io.EOF {
		t.Fatalf("got %v", err)
	}
}

// fakeGuacd plays guacd's side of the handshake on one end of a pipe and reports what the
// other end sent.
func fakeGuacd(t *testing.T, args []string, answer string) (net.Conn, chan map[string][]string) {
	t.Helper()
	ours, theirs := net.Pipe()
	seen := make(chan map[string][]string, 1)
	go func() {
		defer theirs.Close()
		got := map[string][]string{}
		reader := NewReader(theirs, 1<<16)
		_, parts, err := reader.Next()
		if err != nil {
			seen <- got
			return
		}
		got[parts[0]] = parts[1:]
		io.WriteString(theirs, Encode(append([]string{"args"}, args...)...)) //nolint:errcheck
		for {
			_, parts, err := reader.Next()
			if err != nil {
				break
			}
			got[parts[0]] = parts[1:]
			if parts[0] == "connect" {
				io.WriteString(theirs, answer) //nolint:errcheck
				break
			}
		}
		seen <- got
	}()
	t.Cleanup(func() { ours.Close() })
	return ours, seen
}

func TestHandshakeFillsInWhatGuacdAsksFor(t *testing.T) {
	args := []string{"VERSION_1_5_0", "hostname", "port", "username", "password", "domain", "security", "ignore-cert",
		"read-only", "disable-copy", "disable-paste", "disable-audio", "resize-method", "future-option"}
	conn, seen := fakeGuacd(t, args, Encode("ready", "$abc"))
	reader, err := Handshake(conn, Settings{Protocol: "rdp", Host: "192.0.2.7", Port: 3389, Username: "tester", Password: "s3cret;pass",
		Domain: "OFFICE", Security: "nla", IgnoreCertificate: true, ReadOnly: true, NoClipboard: true, Width: 1280, Height: 720, DPI: 96})
	if err != nil || reader == nil {
		t.Fatalf("handshake: %v", err)
	}
	got := <-seen
	if !reflect.DeepEqual(got["select"], []string{"rdp"}) {
		t.Fatalf("select: %q", got["select"])
	}
	if !reflect.DeepEqual(got["size"], []string{"1280", "720", "96"}) {
		t.Fatalf("size: %q", got["size"])
	}
	if _, ok := got["image"]; !ok {
		t.Fatal("no image formats were offered")
	}
	want := []string{"VERSION_1_5_0", "192.0.2.7", "3389", "tester", "s3cret;pass", "OFFICE", "nla", "true", "true", "true", "true", "true", "display-update", ""}
	if !reflect.DeepEqual(got["connect"], want) {
		t.Fatalf("connect:\n got %q\nwant %q", got["connect"], want)
	}
}

func TestHandshakeLeavesSwitchesEmptyWhenOff(t *testing.T) {
	args := []string{"VERSION_1_5_0", "hostname", "port", "username", "password", "read-only", "disable-copy", "disable-paste", "domain", "security", "ignore-cert"}
	conn, seen := fakeGuacd(t, args, Encode("ready", "$abc"))
	if _, err := Handshake(conn, Settings{Protocol: "vnc", Host: "192.0.2.8", Port: 5900, Password: "pw", Domain: "X", Security: "nla", IgnoreCertificate: true}); err != nil {
		t.Fatal(err)
	}
	// VNC has no domain, security mode or certificate: nothing is sent for them even if set.
	want := []string{"VERSION_1_5_0", "192.0.2.8", "5900", "", "pw", "", "", "", "", "", ""}
	if got := (<-seen)["connect"]; !reflect.DeepEqual(got, want) {
		t.Fatalf("connect:\n got %q\nwant %q", got, want)
	}
}

func TestHandshakeReportsGuacdsError(t *testing.T) {
	conn, _ := fakeGuacd(t, []string{"VERSION_1_5_0", "hostname"}, Encode("error", "Nope", "769"))
	_, err := Handshake(conn, Settings{Protocol: "rdp", Host: "192.0.2.7", Port: 3389})
	var status *StatusError
	if !errors.As(err, &status) || status.Code != 769 || status.Message != "Nope" {
		t.Fatalf("got %v", err)
	}
	// guacd that hangs up without a word is an error too.
	conn, _ = fakeGuacd(t, []string{"VERSION_1_5_0", "hostname"}, "")
	if _, err := Handshake(conn, Settings{Protocol: "rdp", Host: "192.0.2.7", Port: 3389}); err == nil {
		t.Fatal("a closed connection passed as a handshake")
	}
	// A protocol this server does not offer never reaches guacd.
	if _, err := Handshake(conn, Settings{Protocol: "ssh", Host: "192.0.2.7", Port: 22}); err == nil {
		t.Fatal("ssh was accepted")
	}
}

func TestAllowed(t *testing.T) {
	type mode struct{ control, clipboard bool }
	all := []mode{{false, false}, {true, false}, {false, true}, {true, true}}
	for _, m := range all {
		for _, op := range []string{"sync", "nop", "disconnect", "size", "ack"} {
			if !Allowed(op, m.control, m.clipboard) {
				t.Errorf("%s refused with %+v", op, m)
			}
		}
		// Never, whatever was granted: the handshake is the server's, and files, pipes,
		// microphones and argument changes are not offered.
		for _, op := range []string{"select", "connect", "file", "pipe", "put", "get", "argv", "audio", "video", "image", "name", "timezone", "", "error", "ready", "args", "unknown"} {
			if Allowed(op, m.control, m.clipboard) {
				t.Errorf("%q allowed with %+v", op, m)
			}
		}
		for _, op := range []string{"mouse", "key", "touch"} {
			if Allowed(op, m.control, m.clipboard) != m.control {
				t.Errorf("%s with %+v", op, m)
			}
		}
		for _, op := range []string{"clipboard", "blob", "end"} {
			if Allowed(op, m.control, m.clipboard) != m.clipboard {
				t.Errorf("%s with %+v", op, m)
			}
		}
	}
}

func TestDetail(t *testing.T) {
	for code, want := range map[int]string{769: "sign_in_refused", 771: "sign_in_refused", 514: "unreachable", 519: "unreachable", 520: "unreachable",
		521: "taken_over", 512: "gateway_failed", 515: "gateway_failed", 0: "gateway_failed", 9999: "gateway_failed"} {
		if got := Detail(code); got != want {
			t.Errorf("%d: got %s, want %s", code, got, want)
		}
	}
}
