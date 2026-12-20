// Package guac speaks the Guacamole protocol to guacd, the program that turns RDP and VNC
// into a stream of drawing instructions a browser can show.
//
// The server uses it for three things: to open a connection for a person (the handshake,
// in which the server itself fills in the address and the sign-in), to cut the stream into
// whole instructions, and to decide which instructions a browser may send afterwards.
//
// An instruction is a list of elements, each written as its length in characters, a dot and
// the text: "4.size,4.1024,3.768;". The first element is the opcode.
package guac

import (
	"bufio"
	"errors"
	"fmt"
	"io"
	"strconv"
	"strings"
	"unicode/utf8"
)

// Encode writes one instruction. Lengths count characters (Unicode code points), as guacd
// and guacamole-common-js do.
func Encode(parts ...string) string {
	var b strings.Builder
	for i, part := range parts {
		if i > 0 {
			b.WriteByte(',')
		}
		b.WriteString(strconv.Itoa(utf8.RuneCountInString(part)))
		b.WriteByte('.')
		b.WriteString(part)
	}
	b.WriteByte(';')
	return b.String()
}

// Decode reads text that is exactly one instruction.
func Decode(instruction string) ([]string, error) {
	reader := NewReader(strings.NewReader(instruction), len(instruction)+1)
	_, parts, err := reader.Next()
	if err != nil {
		if err == io.EOF {
			err = errors.New("guac: empty instruction")
		}
		return nil, err
	}
	if _, _, err := reader.Next(); err != io.EOF {
		return nil, errors.New("guac: more than one instruction")
	}
	return parts, nil
}

// Reader cuts a stream into instructions.
type Reader struct {
	br    *bufio.Reader
	limit int
}

// NewReader reads instructions from r. One longer than limit bytes is an error: the other
// side is not speaking the protocol, or is trying to fill memory.
func NewReader(r io.Reader, limit int) *Reader {
	return &Reader{br: bufio.NewReaderSize(r, 32*1024), limit: limit}
}

// Buffered reports whether more bytes have already arrived.
func (r *Reader) Buffered() bool { return r.br.Buffered() > 0 }

var errMalformed = errors.New("guac: malformed instruction")

// Next returns the next instruction: its text exactly as it arrived, and its elements. At a
// clean end of the stream it returns io.EOF; an end in the middle of an instruction is an
// error.
func (r *Reader) Next() (raw string, parts []string, err error) {
	var text strings.Builder
	var bounds [][2]int
	started := false
	fail := func(err error) (string, []string, error) {
		if err == io.EOF && started {
			err = io.ErrUnexpectedEOF
		}
		return "", nil, err
	}
	for {
		// The length: digits up to a dot.
		length, digits := 0, 0
		for {
			c, err := r.br.ReadByte()
			if err != nil {
				return fail(err)
			}
			started = true
			text.WriteByte(c)
			if c == '.' {
				break
			}
			if c < '0' || c > '9' || digits == 9 {
				return fail(errMalformed)
			}
			length, digits = length*10+int(c-'0'), digits+1
		}
		if digits == 0 {
			return fail(errMalformed)
		}
		// The text: that many characters. A run of plain ASCII is taken in one step.
		start := text.Len()
		for length > 0 {
			if _, err := r.br.Peek(1); err != nil {
				return fail(err)
			}
			buf, _ := r.br.Peek(min(r.br.Buffered(), length))
			n := 0
			for n < len(buf) && buf[n] < utf8.RuneSelf {
				n++
			}
			if n > 0 {
				text.Write(buf[:n])
				r.br.Discard(n) //nolint:errcheck
				length -= n
			} else {
				c, size, err := r.br.ReadRune()
				if err != nil {
					return fail(err)
				}
				if c == utf8.RuneError && size == 1 {
					return fail(errMalformed)
				}
				text.WriteRune(c)
				length--
			}
			if text.Len() > r.limit {
				return fail(fmt.Errorf("guac: instruction longer than %d bytes", r.limit))
			}
		}
		bounds = append(bounds, [2]int{start, text.Len()})
		c, err := r.br.ReadByte()
		if err != nil {
			return fail(err)
		}
		text.WriteByte(c)
		if text.Len() > r.limit {
			return fail(fmt.Errorf("guac: instruction longer than %d bytes", r.limit))
		}
		if c == ';' {
			break
		}
		if c != ',' {
			return fail(errMalformed)
		}
	}
	raw = text.String()
	parts = make([]string, len(bounds))
	for i, b := range bounds {
		parts[i] = raw[b[0]:b[1]]
	}
	return raw, parts, nil
}

// Settings is what the server asks guacd to connect to, and how.
type Settings struct {
	Protocol          string // "rdp" or "vnc"
	Host              string
	Port              int
	Username          string
	Password          string
	Domain            string // RDP only
	Security          string // RDP only: any, nla, tls or rdp
	IgnoreCertificate bool   // RDP only
	ReadOnly          bool   // guacd itself ignores keys and pointer
	NoClipboard       bool   // guacd itself passes no copy or paste
	Width, Height     int
	DPI               int
}

// StatusError is an error instruction from guacd: its words and its status code.
type StatusError struct {
	Code    int
	Message string
}

func (e *StatusError) Error() string { return fmt.Sprintf("guacd: %s (status %d)", e.Message, e.Code) }

// maxInstruction is the longest instruction taken from guacd. Its own pieces of picture are
// a few kilobytes each.
const maxInstruction = 1 << 20

// Handshake opens a connection on conn, which must be a fresh connection to guacd. guacd
// names the settings it knows; every one this server does not set on purpose is left empty,
// which is guacd's "off" for all of them (shared drives, printing, recording, and so on).
// It returns the reader to go on reading with: it may already hold bytes that came after
// the handshake.
func Handshake(conn io.ReadWriter, s Settings) (*Reader, error) {
	if s.Protocol != "rdp" && s.Protocol != "vnc" {
		return nil, fmt.Errorf("guac: protocol %q is not offered", s.Protocol)
	}
	reader := NewReader(conn, maxInstruction)
	if _, err := io.WriteString(conn, Encode("select", s.Protocol)); err != nil {
		return nil, err
	}
	_, args, err := reader.Next()
	if err != nil {
		return nil, fmt.Errorf("guac: no answer to select: %w", err)
	}
	if args[0] == "error" {
		return nil, statusOf(args)
	}
	if args[0] != "args" {
		return nil, fmt.Errorf("guac: expected args, got %q", args[0])
	}
	width, height, dpi := s.Width, s.Height, s.DPI
	if width <= 0 || height <= 0 {
		width, height = 1024, 768
	}
	if dpi <= 0 {
		dpi = 96
	}
	values := make([]string, 0, len(args))
	values = append(values, "connect")
	for _, name := range args[1:] {
		values = append(values, s.value(name))
	}
	hello := Encode("size", strconv.Itoa(width), strconv.Itoa(height), strconv.Itoa(dpi)) +
		Encode("audio") + Encode("video") + Encode("image", "image/png", "image/jpeg", "image/webp") +
		Encode(values...)
	if _, err := io.WriteString(conn, hello); err != nil {
		return nil, err
	}
	_, ready, err := reader.Next()
	if err != nil {
		return nil, fmt.Errorf("guac: no answer to connect: %w", err)
	}
	if ready[0] == "error" {
		return nil, statusOf(ready)
	}
	if ready[0] != "ready" {
		return nil, fmt.Errorf("guac: expected ready, got %q", ready[0])
	}
	return reader, nil
}

// value is what guacd is told for one of the settings it named.
func (s Settings) value(name string) string {
	on := func(yes bool) string {
		if yes {
			return "true"
		}
		return ""
	}
	rdp := s.Protocol == "rdp"
	switch {
	case strings.HasPrefix(name, "VERSION_"):
		return name // the protocol version guacd offered, said back to it
	case name == "hostname":
		return s.Host
	case name == "port":
		return strconv.Itoa(s.Port)
	case name == "username":
		return s.Username
	case name == "password":
		return s.Password
	case name == "read-only":
		return on(s.ReadOnly)
	case name == "disable-copy", name == "disable-paste":
		return on(s.NoClipboard)
	case rdp && name == "domain":
		return s.Domain
	case rdp && name == "security":
		return s.Security
	case rdp && name == "ignore-cert":
		return on(s.IgnoreCertificate)
	case rdp && name == "disable-audio":
		return "true" // sound is not offered
	case rdp && name == "resize-method":
		return "display-update" // the remote screen follows the browser window
	}
	return ""
}

// ErrorOf turns an error instruction's elements into a StatusError.
func ErrorOf(parts []string) *StatusError { return statusOf(parts) }

func statusOf(parts []string) *StatusError {
	e := &StatusError{}
	if len(parts) > 1 {
		e.Message = parts[1]
	}
	if len(parts) > 2 {
		e.Code, _ = strconv.Atoi(parts[2])
	}
	return e
}

// Allowed reports whether a browser may send an instruction with this opcode once the
// connection is open. The list is everything a session needs and nothing else: the handshake
// belongs to the server, and files, pipes, microphones and changed settings are not offered.
// Without control, keys and pointer never reach guacd; without clipboard, neither does text.
func Allowed(opcode string, control, clipboard bool) bool {
	switch opcode {
	case "sync", "nop", "disconnect", "size", "ack":
		return true
	case "mouse", "key", "touch":
		return control
	case "clipboard", "blob", "end":
		return clipboard
	}
	return false
}

// Detail names why guacd gave up, in the server's own short list of reasons.
func Detail(code int) string {
	switch code {
	case 0x0301, 0x0303: // not signed in, or signed in and not allowed
		return "sign_in_refused"
	case 0x0202, 0x0207, 0x0208: // no answer in time, not found, not accepting connections
		return "unreachable"
	case 0x0209: // another sign-in took the session over
		return "taken_over"
	}
	return "gateway_failed"
}
