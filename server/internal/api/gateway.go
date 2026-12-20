package api

import (
	"context"
	"encoding/json"
	"errors"
	"net"
	"net/netip"
	"regexp"
	"strconv"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/guac"
)

// A computer reached by RDP or VNC runs nothing of ours. The server connects to it through
// guacd, with the address and sign-in an owner or admin stored here. Nobody at that computer
// is asked, so adding one, pointing it somewhere else and changing its sign-in all need a
// recent proof of who is doing it.

// gatewayInfo is what the API shows of such a computer. The sign-in is never part of it.
type gatewayInfo struct {
	Host              string `json:"host"`
	Port              int    `json:"port"`
	Security          string `json:"security,omitempty"`
	IgnoreCertificate *bool  `json:"ignore_certificate,omitempty"`
	Domain            string `json:"domain,omitempty"`
	Credentials       string `json:"credentials"` // "stored" or "ask"
}

// gatewayOptions is the gateway_options column.
type gatewayOptions struct {
	Security          string `json:"security,omitempty"`
	IgnoreCertificate bool   `json:"ignore_certificate"`
	Domain            string `json:"domain,omitempty"`
}

// gatewaySecret is the gateway_secret column before it is sealed.
type gatewaySecret struct {
	Username string `json:"username"`
	Password string `json:"password"`
}

var gatewayCapabilities = []string{"view", "control", "clipboard"}

var rdpSecurity = []string{"any", "nla", "tls", "rdp"}

func defaultPort(connection string) int {
	if connection == "vnc" {
		return 5900
	}
	return 3389
}

func gatewayInfoOf(connection, host string, port int, options []byte, stored bool) (*gatewayInfo, error) {
	var o gatewayOptions
	if err := json.Unmarshal(options, &o); err != nil {
		return nil, err
	}
	g := &gatewayInfo{Host: host, Port: port, Credentials: "ask"}
	if stored {
		g.Credentials = "stored"
	}
	if connection == "rdp" {
		ignore := o.IgnoreCertificate
		g.Security, g.IgnoreCertificate, g.Domain = o.Security, &ignore, o.Domain
	}
	return g, nil
}

// ---------------------------------------------------------------- the address

var hostName = regexp.MustCompile(`^[A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?(\.[A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?)*\.?$`)

// forbidden reports whether an address can never be another computer to connect to: this
// server itself, or an address with a special meaning. Private networks are fine: a
// computer on the owner's own network is the usual case.
func forbidden(addr netip.Addr, own []netip.Addr) bool {
	addr = addr.Unmap().WithZone("")
	if !addr.IsValid() || addr.IsLoopback() || addr.IsUnspecified() || addr.IsLinkLocalUnicast() || addr.IsMulticast() {
		return true
	}
	for _, mine := range own {
		if mine.Unmap().WithZone("") == addr {
			return true
		}
	}
	return false
}

// hostProblem checks an address as it is typed, without looking a name up: the computer may
// be switched off, or its name may only be known on another day. It returns what is wrong, or "".
func hostProblem(host string) string {
	const wrong = "Give a name or an IP address of another computer."
	if host == "" || len(host) > 253 {
		return wrong
	}
	if addr, err := netip.ParseAddr(host); err == nil {
		if addr.Zone() != "" || forbidden(addr, nil) {
			return "This address is the server itself or has a special meaning. " + wrong
		}
		return ""
	}
	lower := strings.TrimSuffix(strings.ToLower(host), ".")
	if !hostName.MatchString(host) || lower == "localhost" || strings.HasSuffix(lower, ".localhost") {
		return wrong
	}
	return ""
}

// ownAddresses lists the addresses of this server's own network interfaces.
func ownAddresses() []netip.Addr {
	var own []netip.Addr
	addrs, _ := net.InterfaceAddrs()
	for _, a := range addrs {
		if ipnet, ok := a.(*net.IPNet); ok {
			if addr, ok := netip.AddrFromSlice(ipnet.IP); ok {
				own = append(own, addr.Unmap())
			}
		}
	}
	return own
}

// checkAddress resolves host the way guacd would and refuses it when any answer is an
// address that may not be connected to. It runs at every connection, because what a name
// points to can change after it was saved. The addresses it returns are the ones checked.
func checkAddress(ctx context.Context, host string, own []netip.Addr) ([]netip.Addr, error) {
	if problem := hostProblem(host); problem != "" {
		return nil, errors.New(problem)
	}
	var addrs []netip.Addr
	if addr, err := netip.ParseAddr(host); err == nil {
		addrs = []netip.Addr{addr}
	} else {
		ctx, cancel := context.WithTimeout(ctx, 5*time.Second)
		defer cancel()
		if addrs, err = net.DefaultResolver.LookupNetIP(ctx, "ip", host); err != nil {
			return nil, err
		}
	}
	if len(addrs) == 0 {
		return nil, errors.New("the name has no address")
	}
	for i, addr := range addrs {
		if forbidden(addr, own) {
			return nil, errors.New("the name points to this server or to a special address")
		}
		addrs[i] = addr.Unmap()
	}
	return addrs, nil
}

// ---------------------------------------------------------------- adding and changing

// gatewayInput is the part of a request that describes the connection. A nil field was
// not sent.
type gatewayInput struct {
	Host              *string `json:"host"`
	Port              *int    `json:"port"`
	Security          *string `json:"security"`
	IgnoreCertificate *bool   `json:"ignore_certificate"`
	Domain            *string `json:"domain"`
}

func (in gatewayInput) any() bool {
	return in.Host != nil || in.Port != nil || in.Security != nil || in.IgnoreCertificate != nil || in.Domain != nil
}

// apply puts the sent fields over the current ones and says what is wrong with the result.
func (in gatewayInput) apply(connection string, host *string, port *int, o *gatewayOptions, fields map[string]string) {
	if in.Host != nil {
		*host = strings.TrimSpace(*in.Host)
	}
	if problem := hostProblem(*host); problem != "" {
		fields["host"] = problem
	}
	if in.Port != nil {
		*port = *in.Port
	}
	if *port < 1 || *port > 65535 {
		fields["port"] = "Use a port from 1 to 65535."
	}
	if connection != "rdp" {
		const only = "Only for RDP."
		if in.Security != nil {
			fields["security"] = only
		}
		if in.IgnoreCertificate != nil {
			fields["ignore_certificate"] = only
		}
		if in.Domain != nil {
			fields["domain"] = only
		}
		return
	}
	if in.Security != nil {
		o.Security = *in.Security
	}
	if !contains(rdpSecurity, o.Security) {
		fields["security"] = "Use any, nla, tls or rdp."
	}
	if in.IgnoreCertificate != nil {
		o.IgnoreCertificate = *in.IgnoreCertificate
	}
	if in.Domain != nil {
		o.Domain = strings.TrimSpace(*in.Domain)
	}
	if len(o.Domain) > 128 {
		fields["domain"] = "At most 128 characters."
	}
}

func contains(list []string, v string) bool {
	for _, item := range list {
		if item == v {
			return true
		}
	}
	return false
}

// sealSignIn checks a sign-in and seals it. Both empty means "ask each time": nil.
func (s *Server) sealSignIn(username, password string, fields map[string]string) []byte {
	if len(username) > 256 {
		fields["username"] = "At most 256 characters."
	}
	if len(password) > 1024 {
		fields["password"] = "At most 1024 characters."
	}
	if username == "" && password == "" {
		return nil
	}
	if password == "" {
		fields["password"] = "Give the password too, or leave both empty to be asked each time."
		return nil
	}
	plain, _ := json.Marshal(gatewaySecret{Username: username, Password: password})
	return s.sealer.Seal("gateway", plain)
}

func (s *Server) addDevice(q *request) error {
	var body struct {
		Name       string    `json:"name"`
		GroupID    uuid.UUID `json:"group_id"`
		Connection string    `json:"connection"`
		gatewayInput
		Username string `json:"username"`
		Password string `json:"password"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	if err := q.requireRecent(); err != nil {
		return err
	}
	fields := map[string]string{}
	body.Name = strings.TrimSpace(body.Name)
	if body.Name == "" || len(body.Name) > 128 {
		fields["name"] = "Use 1 to 128 characters."
	}
	if body.Connection != "rdp" && body.Connection != "vnc" {
		fields["connection"] = "Use rdp or vnc. Other computers are added with the Remvanta app."
		return errInvalid("Some values are not valid.", fields)
	}
	// Most Windows computers show a certificate nobody else can check, so that check is off
	// unless it is asked for.
	host, port, options := "", defaultPort(body.Connection), gatewayOptions{Security: "any", IgnoreCertificate: true}
	if body.Connection != "rdp" {
		options = gatewayOptions{}
	}
	if body.Host == nil {
		body.Host = &host
	}
	body.gatewayInput.apply(body.Connection, &host, &port, &options, fields)
	sealed := s.sealSignIn(body.Username, body.Password, fields)
	if len(fields) > 0 {
		return errInvalid("Some values are not valid.", fields)
	}
	optionsJSON, _ := json.Marshal(options)

	var created device
	err := s.tx(q.ctx(), func(tx pgx.Tx) error {
		group, err := s.groupExists(q, tx, body.GroupID)
		if err != nil {
			return errField("group_id", "No such group.")
		}
		id := uuid.Must(uuid.NewV7())
		created, err = s.scanDevice(tx.QueryRow(q.ctx(), `INSERT INTO devices AS d (id, tenant_id, group_id, name, platform, capabilities, connection,
				gateway_host, gateway_port, gateway_options, gateway_secret)
			VALUES ($1,$2,$3,$4,'other',$5,$6,$7,$8,$9,$10) RETURNING `+deviceColumns,
			id, s.tenantID, body.GroupID, body.Name, gatewayCapabilities, body.Connection, host, port, optionsJSON, sealed))
		if err != nil {
			return err
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "device.added", DeviceID: &id, DeviceName: body.Name,
			Metadata: map[string]string{"connection": body.Connection, "host": host, "port": strconv.Itoa(port), "group": group, "sign_in": created.Gateway.Credentials}}))
	})
	if err != nil {
		return err
	}
	return q.json(201, created)
}

// updateGateway changes where an RDP/VNC computer points or how it is signed in to, inside
// updateDevice's transaction. meta collects what goes in the audit line.
func (s *Server) updateGateway(q *request, tx pgx.Tx, current device, in gatewayInput, signIn *gatewaySecret, meta map[string]string) error {
	if !in.any() && signIn == nil {
		return nil
	}
	if current.Connection == "app" {
		fields := map[string]string{}
		const only = "Only for a computer reached by RDP or VNC."
		for name, sent := range map[string]bool{"host": in.Host != nil, "port": in.Port != nil, "security": in.Security != nil,
			"ignore_certificate": in.IgnoreCertificate != nil, "domain": in.Domain != nil, "credentials": signIn != nil} {
			if sent {
				fields[name] = only
			}
		}
		return errInvalid("Some values are not valid.", fields)
	}
	if err := q.requireRecent(); err != nil {
		return err
	}
	fields := map[string]string{}
	g := current.Gateway
	host, port, options := g.Host, g.Port, gatewayOptions{Security: g.Security, Domain: g.Domain}
	if g.IgnoreCertificate != nil {
		options.IgnoreCertificate = *g.IgnoreCertificate
	}
	in.apply(current.Connection, &host, &port, &options, fields)
	var sealed []byte
	if signIn != nil {
		sealed = s.sealSignIn(signIn.Username, signIn.Password, fields)
	} else if g.Credentials == "stored" && (host != g.Host || port != g.Port) {
		// The stored sign-in belongs to the address it was stored for. Kept with a new
		// address, the old computer's password would be handed to another machine.
		fields["credentials"] = "Enter the sign-in for the new address, or choose to be asked each time. The stored one belongs to the old address."
	}
	if len(fields) > 0 {
		return errInvalid("Some values are not valid.", fields)
	}
	optionsJSON, _ := json.Marshal(options)
	if _, err := tx.Exec(q.ctx(), `UPDATE devices SET gateway_host=$2, gateway_port=$3, gateway_options=$4,
		gateway_secret = CASE WHEN $5::boolean THEN $6::bytea ELSE gateway_secret END WHERE id=$1`,
		current.ID, host, port, optionsJSON, signIn != nil, sealed); err != nil {
		return err
	}
	if host != g.Host || port != g.Port {
		meta["host"], meta["port"] = host, strconv.Itoa(port)
	}
	if signIn != nil {
		meta["sign_in"] = "ask"
		if sealed != nil {
			meta["sign_in"] = "stored"
		}
	}
	return nil
}

// gatewayTarget reads what guacd needs to reach an RDP/VNC computer, with the stored
// sign-in opened. stored says whether there was one.
func (s *Server) gatewayTarget(ctx context.Context, db querier, id uuid.UUID) (target guac.Settings, stored bool, err error) {
	var options, sealed []byte
	if err := db.QueryRow(ctx, `SELECT connection, gateway_host, gateway_port, gateway_options, gateway_secret FROM devices
		WHERE id=$1 AND tenant_id=$2 AND revoked_at IS NULL AND connection <> 'app'`, id, s.tenantID).
		Scan(&target.Protocol, &target.Host, &target.Port, &options, &sealed); err != nil {
		return target, false, err
	}
	var o gatewayOptions
	if err := json.Unmarshal(options, &o); err != nil {
		return target, false, err
	}
	target.Security, target.IgnoreCertificate, target.Domain = o.Security, o.IgnoreCertificate, o.Domain
	if sealed != nil {
		plain, err := s.sealer.Open("gateway", sealed)
		if err != nil {
			return target, false, err
		}
		var secret gatewaySecret
		if err := json.Unmarshal(plain, &secret); err != nil {
			return target, false, err
		}
		target.Username, target.Password, stored = secret.Username, secret.Password, true
	}
	return target, stored, nil
}
