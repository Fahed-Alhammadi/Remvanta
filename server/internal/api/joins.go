package api

import (
	"context"
	"net/http"
	"net/netip"
	"slices"
	"strings"
	"sync"
	"time"
	"unicode"
	"unicode/utf8"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/secure"
)

// A computer asks to be added, and an owner or admin accepts it in the console. Until then
// it has nothing: no entry, no token. Requests live in memory only. This is one process, a
// request lasts minutes, and what a stranger sends never reaches the database.
//
// Both screens show a code. So that nobody in between can choose it, the computer first
// commits to a secret, the server then adds its own random nonce, and only after that does
// the computer show the secret. The code comes from the server's key, the computer's key and both values.

const (
	joinTTL = 15 * time.Minute
	// A computer shows its secret right after it asked. One that does not is dropped soon.
	joinRevealTTL = time.Minute
	// An answered request is kept this long, so that the computer hears the answer.
	joinAnswerTTL = 15 * time.Minute
	// How long after the console last asked for it the window for adding a computer counts as open.
	joinWindow = 15 * time.Second
)

// joinLimits bound what strangers can do. While an owner or admin has the window for adding a
// computer open there is more room, so that a flood before that cannot keep their own computer out.
type joinLimits struct {
	perAddress int // waiting, from one address
	waiting    int // waiting in all
	silent     int // that did not show their secret yet
	asks       int // new ones in joinTTL. This is also what bounds guessing at the code.
}

func joinLimitsFor(open bool) joinLimits {
	if open {
		return joinLimits{perAddress: 10, waiting: 40, silent: 80, asks: 2000}
	}
	return joinLimits{perAddress: 5, waiting: 10, silent: 20, asks: 60}
}

const (
	// joinsPerAddress is how many new ones one address may send in joinTTL.
	joinsPerAddress = 20
	// joinsAtHome is the room kept, while the window is open, for computers at the same address
	// as the person who has it open. Nobody elsewhere can use it up.
	joinsAtHome = 50
)

type joinRequest struct {
	ID           uuid.UUID `json:"id"`
	Code         string    `json:"code"`
	Name         string    `json:"name"`
	Platform     string    `json:"platform"`
	OSVersion    string    `json:"os_version,omitempty"`
	AgentVersion string    `json:"agent_version"`
	// IP is where the request came from, as far as this server can tell. ThroughProxy: that is
	// the address of a proxy this server was not told to trust, and says nothing about the computer.
	IP            string    `json:"ip"`
	ThroughProxy  bool      `json:"through_proxy,omitempty"`
	CreatedAt     time.Time `json:"created_at"`
	ExpiresAt     time.Time `json:"expires_at"`
	keyProtection string
	commitment    []byte
	nonce         []byte
	publicKey     []byte
	state         string // "", then "waiting", then "accepting", "accepted" or "rejected"
	device        *device
}

type joins struct {
	mu        sync.Mutex
	all       map[uuid.UUID]*joinRequest
	openUntil time.Time
	openFrom  string    // the address group of the person who has the window open
	since     time.Time // when the counts below began
	asks      int
	home      int
	proxied   int
	from      map[string]int
}

// sweep forgets what ran out. The caller holds the lock.
func (j *joins) sweep(now time.Time) (ranOut []joinRequest) {
	for id, r := range j.all {
		if r.state != "accepting" && now.After(r.ExpiresAt) {
			if r.state == "waiting" {
				ranOut = append(ranOut, *r)
			}
			delete(j.all, id)
		}
	}
	return ranOut
}

// add keeps a new request, or says that there is no room. What waits already is never pushed out.
func (j *joins) add(r *joinRequest, now time.Time) bool {
	j.mu.Lock()
	defer j.mu.Unlock()
	open := now.Before(j.openUntil)
	limits := joinLimitsFor(open)
	if now.Sub(j.since) > joinTTL {
		j.since, j.asks, j.home, j.proxied, j.from = now, 0, 0, 0, map[string]int{}
	}
	from := addressGroup(r.IP)
	if open && from == j.openFrom && !r.ThroughProxy && j.home < joinsAtHome {
		j.home++
		j.all[r.ID] = r
		return true
	}
	fromAddress, proxied, waiting, silent := 0, 0, 0, 0
	for _, other := range j.all {
		switch other.state {
		case "":
			silent++
		case "waiting", "accepting":
			waiting++
		default:
			continue
		}
		if addressGroup(other.IP) == from {
			fromAddress++
		}
		if other.ThroughProxy {
			proxied++
		}
	}
	if j.asks >= limits.asks || waiting >= limits.waiting || silent >= limits.silent {
		return false
	}
	if r.ThroughProxy {
		// A proxy's address stands for everybody behind it: no limit for one address then. But
		// anybody can look like a proxy, so all of these together get half of the room.
		if j.proxied >= limits.asks/2 || proxied >= limits.waiting/2 {
			return false
		}
		j.proxied++
	} else if j.from[from] >= joinsPerAddress || fromAddress >= limits.perAddress {
		return false
	}
	j.asks++
	j.from[from]++
	j.all[r.ID] = r
	return true
}

// addressGroup is what counts as one address: a home gets a whole /64 of IPv6.
func addressGroup(ip string) string {
	addr, err := netip.ParseAddr(ip)
	if err != nil {
		return ip
	}
	if addr = addr.Unmap().WithZone(""); addr.Is6() {
		if net, err := addr.Prefix(64); err == nil {
			return net.String()
		}
	}
	return addr.String()
}

func (s *Server) sweepJoins(ctx context.Context) {
	s.joins.mu.Lock()
	ranOut := s.joins.sweep(s.now())
	s.joins.mu.Unlock()
	for _, r := range ranOut {
		if err := s.audit(ctx, s.db, r.audit("device.join_expired", "failure")); err != nil {
			s.log.Error("audit", "error", err)
		}
	}
}

func (r *joinRequest) audit(event, outcome string) auditEntry {
	return auditEntry{Event: event, Outcome: outcome, DeviceName: r.Name, Metadata: map[string]string{"platform": r.Platform, "from": r.IP}}
}

// plainText is text from a stranger as it may be shown to a person who decides by it: one line,
// without what hides, reorders or overlays text. What is left out is not refused: a computer may
// carry an emoji in its name.
func plainText(text string, most int) string {
	var out strings.Builder
	marks := 0
	for _, r := range text {
		if unicode.Is(unicode.M, r) {
			marks++
		} else {
			marks = 0
		}
		blank := r == '\u2800' || unicode.In(r, unicode.Other_Default_Ignorable_Code_Point, unicode.Variation_Selector)
		if !unicode.IsPrint(r) || blank || marks > 2 {
			continue
		}
		if out.Len()+utf8.RuneLen(r) > most {
			break
		}
		out.WriteRune(r)
	}
	return strings.TrimSpace(out.String())
}

// hasLetter says whether there is something to read in it.
func hasLetter(text string) bool {
	return strings.ContainsFunc(text, func(r rune) bool { return unicode.IsLetter(r) || unicode.IsNumber(r) })
}

var errJoinGone = &apiError{Status: http.StatusNotFound, Code: "JOIN_GONE", Message: "This request is no longer there. Ask again."}

// agentAskToJoin is the first step: who the computer says it is, its key, and its commitment.
func (s *Server) agentAskToJoin(q *request) error {
	var body struct {
		Commitment    string `json:"commitment"`
		Name          string `json:"name"`
		Platform      string `json:"platform"`
		OSVersion     string `json:"os_version"`
		AgentVersion  string `json:"agent_version"`
		PublicKey     string `json:"public_key"`
		KeyProtection string `json:"key_protection"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	if !s.set().Devices.AllowRequests {
		return &apiError{Status: http.StatusForbidden, Code: "JOIN_OFF", Message: "This server takes no new computers right now. Turn on \"Allow new computers to ask\" on its web page, under Devices."}
	}
	fields := map[string]string{}
	name := plainText(body.Name, 128)
	if !hasLetter(name) {
		fields["name"] = "Needs a letter or a number."
	}
	if !slices.Contains([]string{"macos", "windows", "linux"}, body.Platform) {
		fields["platform"] = "Not a supported platform."
	}
	if body.KeyProtection != "hardware" && body.KeyProtection != "software" {
		fields["key_protection"] = "Must be hardware or software."
	}
	version, system := plainText(body.AgentVersion, 32), plainText(body.OSVersion, 64)
	if !hasLetter(version) {
		fields["agent_version"] = "Not valid."
	}
	_, raw, err := secure.ParsePublicKey(body.PublicKey)
	if err != nil {
		fields["public_key"] = "Not a valid P-256 public key."
	}
	commitment, err := secure.Decode(body.Commitment)
	if err != nil || len(commitment) != 32 {
		fields["commitment"] = "Must be 32 bytes."
	}
	if len(fields) > 0 {
		return errInvalid("Some values are not valid.", fields)
	}
	s.sweepJoins(q.ctx())
	now := s.now()
	r := &joinRequest{ID: uuid.Must(uuid.NewV7()), Name: name, Platform: body.Platform, OSVersion: system, AgentVersion: version, IP: q.ip, CreatedAt: now,
		ExpiresAt: now.Add(joinRevealTTL), keyProtection: body.KeyProtection, commitment: commitment, nonce: secure.RandomBytes(32), publicKey: raw,
		ThroughProxy: q.r.Header.Get("X-Forwarded-For") != "" && s.clientIP(q.r.RemoteAddr, "") == q.ip}
	if !s.joins.add(r, now) {
		return &apiError{Status: http.StatusTooManyRequests, Code: "JOIN_FULL", Message: "Too many computers ask right now. Keep \"Add device\" open on the server's web page and try again in a few minutes.", Retry: time.Minute}
	}
	return q.json(http.StatusCreated, map[string]any{"id": r.ID, "nonce": secure.Encode(r.nonce), "expires_at": now.Add(joinTTL)})
}

// agentJoinState is the second step and every question after it. The first time, the computer
// shows its secret with a proof that it holds the key; from then on the request is seen in the
// console. The secret is what says, later, that it is the same computer.
func (s *Server) agentJoinState(q *request) error {
	id, err := q.pathID()
	if err != nil {
		return err
	}
	var body struct {
		Secret string `json:"secret"`
		Proof  string `json:"proof"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	secret, err := secure.Decode(body.Secret)
	if err != nil || len(secret) != 32 {
		return errJoinGone
	}
	s.sweepJoins(q.ctx())
	s.joins.mu.Lock()
	r := s.joins.all[id]
	if r == nil || !secure.Equal(secure.JoinCommitment(r.publicKey, secret), r.commitment) || r.state == "" && !s.set().Devices.AllowRequests {
		s.joins.mu.Unlock()
		return errJoinGone
	}
	if r.state == "" {
		pub, _, err := secure.ParsePublicKey(secure.Encode(r.publicKey))
		if err != nil || !secure.VerifySignature(pub, secure.JoinMessage(r.ID, r.nonce, secret, r.publicKey), body.Proof) {
			delete(s.joins.all, id)
			s.joins.mu.Unlock()
			return errJoinGone
		}
		r.Code = secure.JoinCode(s.publicSigningKey(), r.publicKey, secret, r.nonce)
		r.state, r.ExpiresAt = "waiting", r.CreatedAt.Add(joinTTL)
	}
	now := *r
	s.joins.mu.Unlock()
	out := map[string]any{"state": now.state, "expires_at": now.ExpiresAt}
	switch now.state {
	case "accepting":
		out["state"] = "waiting"
	case "accepted":
		out["device"], out["organization"] = now.device, s.set().Organization
	}
	return q.json(http.StatusOK, out)
}

// agentLeaveJoin takes a request back, when the person at the computer no longer wants it. One
// that was accepted a moment ago and whose computer never signed in is taken back too, so that no
// dead entry stays. A request that did not show its secret keeps its place until its minute is
// over: else leaving would make asking free, and the code could be guessed at.
func (s *Server) agentLeaveJoin(q *request) error {
	id, err := q.pathID()
	if err != nil {
		return err
	}
	var body struct {
		Secret string `json:"secret"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	secret, _ := secure.Decode(body.Secret)
	s.joins.mu.Lock()
	r := s.joins.all[id]
	if r == nil || !secure.Equal(secure.JoinCommitment(r.publicKey, secret), r.commitment) || r.state != "waiting" && r.state != "accepted" {
		s.joins.mu.Unlock()
		return q.noContent()
	}
	left := *r
	delete(s.joins.all, id)
	s.joins.mu.Unlock()
	if left.state == "accepted" {
		if err := s.tx(q.ctx(), func(tx pgx.Tx) error {
			done, err := tx.Exec(q.ctx(), `UPDATE devices SET revoked_at=$2 WHERE id=$1 AND revoked_at IS NULL AND last_seen_at IS NULL`, left.device.ID, s.now())
			if err != nil || done.RowsAffected() == 0 {
				return err
			}
			if _, err := tx.Exec(q.ctx(), `DELETE FROM device_tokens WHERE device_id=$1`, left.device.ID); err != nil {
				return err
			}
			e := left.audit("device.join_left", "success")
			e.DeviceID = &left.device.ID
			return s.audit(q.ctx(), tx, e)
		}); err != nil {
			return err
		}
	}
	return q.noContent()
}

// dropJoins forgets every request that is not answered: new computers may no longer ask.
func (s *Server) dropJoins() {
	s.joins.mu.Lock()
	defer s.joins.mu.Unlock()
	for id, r := range s.joins.all {
		if r.state == "" || r.state == "waiting" {
			delete(s.joins.all, id)
		}
	}
}

// ---------------------------------------------------------------- the console's side

func (s *Server) listJoins(q *request) error {
	s.sweepJoins(q.ctx())
	items := []joinRequest{}
	s.joins.mu.Lock()
	if q.r.URL.Query().Get("adding") == "true" {
		s.joins.openUntil, s.joins.openFrom = s.now().Add(joinWindow), addressGroup(q.ip)
	}
	for _, r := range s.joins.all {
		if r.state == "waiting" {
			items = append(items, *r)
		}
	}
	s.joins.mu.Unlock()
	// In the order they came: the ids grow with time.
	slices.SortFunc(items, func(a, b joinRequest) int { return strings.Compare(a.ID.String(), b.ID.String()) })
	return q.json(http.StatusOK, map[string]any{"items": items, "allowed": s.set().Devices.AllowRequests, "address": s.ownAddress(q)})
}

// takeJoin moves a waiting request on, so that two answers cannot both count.
func (s *Server) takeJoin(q *request, code, to string) (*joinRequest, error) {
	id, err := q.pathID()
	if err != nil {
		return nil, err
	}
	s.sweepJoins(q.ctx())
	s.joins.mu.Lock()
	defer s.joins.mu.Unlock()
	r := s.joins.all[id]
	if r == nil || r.state != "waiting" || r.Code != code {
		return nil, errJoinGone
	}
	r.state = to
	now := *r
	return &now, nil
}

func (s *Server) settleJoin(id uuid.UUID, state string, d *device) {
	s.joins.mu.Lock()
	defer s.joins.mu.Unlock()
	if r := s.joins.all[id]; r != nil {
		r.state, r.device = state, d
		if state == "accepted" {
			// The computer asks every few seconds. It gets time to hear the answer.
			r.ExpiresAt = s.now().Add(joinAnswerTTL)
		}
	}
}

// acceptJoin adds the computer. The code is the one the person saw: the answer is for that
// request and key, whatever else came in meanwhile.
func (s *Server) acceptJoin(q *request) error {
	var body struct {
		Code    string     `json:"code"`
		GroupID *uuid.UUID `json:"group_id"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	if err := q.requireRecent(); err != nil {
		return err
	}
	r, err := s.takeJoin(q, body.Code, "accepting")
	if err != nil {
		return err
	}
	var created device
	done := false
	// Whatever happens below, the request does not stay "accepting".
	defer func() {
		if !done {
			s.settleJoin(r.ID, "waiting", nil)
		}
	}()
	err = s.tx(q.ctx(), func(tx pgx.Tx) error {
		var group uuid.UUID
		if body.GroupID != nil {
			if _, err := s.groupExists(q, tx, *body.GroupID); err != nil {
				return errField("group_id", "No such group.")
			}
			group = *body.GroupID
		} else if err := tx.QueryRow(q.ctx(), `SELECT id FROM groups WHERE tenant_id=$1 ORDER BY id LIMIT 1`, s.tenantID).Scan(&group); isNoRows(err) {
			return errConflict("NO_GROUP", "Make a group first: every computer belongs to one.")
		} else if err != nil {
			return err
		}
		id := uuid.Must(uuid.NewV7())
		var err error
		created, err = s.scanDevice(tx.QueryRow(q.ctx(), `INSERT INTO devices AS d (id, tenant_id, group_id, name, platform, os_version, agent_version, public_key, key_protection)
			VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) RETURNING `+deviceColumns, id, s.tenantID, group, r.Name, r.Platform, r.OSVersion, r.AgentVersion, r.publicKey, r.keyProtection))
		if isUnique(err) {
			return errConflict("KEY_ALREADY_ENROLLED", "This device is already enrolled.")
		} else if err != nil {
			return err
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "device.join_accepted", DeviceID: &id, DeviceName: created.Name,
			Metadata: map[string]string{"platform": r.Platform, "from": r.IP, "key_protection": r.keyProtection}}))
	})
	if err != nil {
		return err
	}
	done = true
	s.settleJoin(r.ID, "accepted", &created)
	return q.json(http.StatusCreated, created)
}

func (s *Server) rejectJoin(q *request) error {
	var body struct {
		Code string `json:"code"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	r, err := s.takeJoin(q, body.Code, "rejected")
	if err != nil {
		return err
	}
	e := r.audit("device.join_rejected", "denied")
	if err := s.audit(q.ctx(), s.db, q.auditAs(e)); err != nil {
		// Not written down: it was not answered.
		s.settleJoin(r.ID, "waiting", nil)
		return err
	}
	return q.noContent()
}
