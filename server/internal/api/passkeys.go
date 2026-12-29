package api

import (
	"bytes"
	"context"
	"encoding/json"
	"net/http"
	"net/url"
	"strings"
	"time"

	"github.com/go-webauthn/webauthn/protocol"
	"github.com/go-webauthn/webauthn/webauthn"
	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/secure"
)

// Passkeys (WebAuthn). A passkey is asked to verify the person (fingerprint, face or PIN),
// so signing in with one counts as two-step sign-in, and it can confirm later that it is
// still the same person. Browsers only offer passkeys over HTTPS or on localhost; over
// plain HTTP on a LAN the console hides them.

const (
	ceremonyTTL = 5 * time.Minute
	maxPasskeys = 10
)

type passkey struct {
	ID         uuid.UUID  `json:"id"`
	Name       string     `json:"name"`
	CreatedAt  time.Time  `json:"created_at"`
	LastUsedAt *time.Time `json:"last_used_at,omitempty"`
}

// passkeyUser is a user as the WebAuthn library wants to see one.
type passkeyUser struct {
	user        user
	credentials []webauthn.Credential
}

func (p passkeyUser) WebAuthnID() []byte   { return p.user.ID[:] }
func (p passkeyUser) WebAuthnName() string { return p.user.Username }
func (p passkeyUser) WebAuthnDisplayName() string {
	if p.user.DisplayName != "" {
		return p.user.DisplayName
	}
	return p.user.Username
}
func (p passkeyUser) WebAuthnCredentials() []webauthn.Credential { return p.credentials }

// ownAddress is this server as the person reaches it: REMVANTA_PUBLIC_URL when that is
// set, else the address this request came to.
func (s *Server) ownAddress(q *request) string {
	if s.cfg.PublicURL != "" {
		return s.cfg.PublicURL
	}
	scheme := "http"
	if s.secureRequest(q) {
		scheme = "https"
	}
	return scheme + "://" + q.r.Host
}

// relyingParty is this server as the browser names it: the address in use, or
// REMVANTA_PUBLIC_URL when that is set.
func (s *Server) relyingParty(q *request) (*webauthn.WebAuthn, error) {
	origin := s.ownAddress(q)
	u, err := url.Parse(origin)
	if err != nil || u.Hostname() == "" {
		return nil, errInvalid("Passkeys are not available at this address.", nil)
	}
	wa, err := webauthn.New(&webauthn.Config{RPID: u.Hostname(), RPDisplayName: "Remvanta " + s.set().Organization, RPOrigins: []string{origin}})
	if err != nil {
		return nil, errInvalid("Passkeys are not available at this address.", nil)
	}
	return wa, nil
}

func (s *Server) credentials(q querier, r *request, userID uuid.UUID) ([]webauthn.Credential, error) {
	rows, err := q.Query(r.ctx(), `SELECT credential FROM passkeys WHERE user_id=$1 ORDER BY id`, userID)
	if err != nil {
		return nil, err
	}
	raws, err := pgx.CollectRows(rows, pgx.RowTo[[]byte])
	if err != nil {
		return nil, err
	}
	out := make([]webauthn.Credential, 0, len(raws))
	for _, raw := range raws {
		var c webauthn.Credential
		if err := json.Unmarshal(raw, &c); err != nil {
			return nil, err
		}
		out = append(out, c)
	}
	return out, nil
}

// saveCeremony keeps the server's half of a ceremony. userID and webSession say who may finish
// it, as far as that is known: nobody is signed in when a sign-in starts.
func (s *Server) saveCeremony(q *request, kind string, userID, webSession *uuid.UUID, data *webauthn.SessionData) (uuid.UUID, error) {
	raw, err := json.Marshal(data)
	if err != nil {
		return uuid.Nil, err
	}
	id := uuid.Must(uuid.NewV7())
	_, err = s.db.Exec(q.ctx(), `INSERT INTO webauthn_ceremonies (id, user_id, web_session_id, kind, data, expires_at) VALUES ($1,$2,$3,$4,$5,$6)`,
		id, userID, webSession, kind, raw, s.now().Add(ceremonyTTL))
	return id, err
}

// takeCeremony returns a stored ceremony and deletes it, so each can be finished once. It must
// be of the same kind, person and sign-in as when it was saved.
func (s *Server) takeCeremony(q *request, raw, kind string, userID, webSession *uuid.UUID) (webauthn.SessionData, error) {
	var data webauthn.SessionData
	id, err := uuid.Parse(raw)
	if err != nil {
		return data, errField("ceremony_id", "Start again.")
	}
	var stored []byte
	err = s.db.QueryRow(q.ctx(), `DELETE FROM webauthn_ceremonies WHERE id=$1 AND kind=$2 AND expires_at > $3
		AND user_id IS NOT DISTINCT FROM $4 AND web_session_id IS NOT DISTINCT FROM $5 RETURNING data`, id, kind, s.now(), userID, webSession).Scan(&stored)
	if isNoRows(err) {
		return data, errField("ceremony_id", "Start again.")
	} else if err != nil {
		return data, err
	}
	err = json.Unmarshal(stored, &data)
	// The library reads the real clock. Tests move ours, so the expiry check above is the
	// one that counts.
	data.Expires = time.Time{}
	return data, err
}

func (s *Server) listPasskeys(q *request) error {
	rows, err := s.db.Query(q.ctx(), `SELECT id, name, created_at, last_used_at FROM passkeys WHERE user_id=$1 ORDER BY id`, q.sess.User.ID)
	if err != nil {
		return err
	}
	items, err := pgx.CollectRows(rows, func(row pgx.CollectableRow) (passkey, error) {
		var p passkey
		return p, row.Scan(&p.ID, &p.Name, &p.CreatedAt, &p.LastUsedAt)
	})
	if err != nil {
		return err
	}
	return q.json(http.StatusOK, map[string]any{"items": items, "next_cursor": nil})
}

func (s *Server) passkeyRegisterOptions(q *request) error {
	if err := q.requireRecent(); err != nil {
		return err
	}
	wa, err := s.relyingParty(q)
	if err != nil {
		return err
	}
	existing, err := s.credentials(s.db, q, q.sess.User.ID)
	if err != nil {
		return err
	}
	if len(existing) >= maxPasskeys {
		return errConflict("TOO_MANY_PASSKEYS", "Remove a passkey before adding another.")
	}
	exclude := make([]protocol.CredentialDescriptor, 0, len(existing))
	for _, c := range existing {
		exclude = append(exclude, c.Descriptor())
	}
	options, data, err := wa.BeginRegistration(passkeyUser{user: q.sess.User, credentials: existing},
		webauthn.WithResidentKeyRequirement(protocol.ResidentKeyRequirementRequired),
		webauthn.WithAuthenticatorSelection(protocol.AuthenticatorSelection{
			ResidentKey: protocol.ResidentKeyRequirementRequired, UserVerification: protocol.VerificationRequired}),
		webauthn.WithConveyancePreference(protocol.PreferNoAttestation),
		webauthn.WithExclusions(exclude))
	if err != nil {
		return err
	}
	id, err := s.saveCeremony(q, "register", &q.sess.User.ID, nil, data)
	if err != nil {
		return err
	}
	return q.json(http.StatusOK, map[string]any{"ceremony_id": id, "options": options.Response})
}

func (s *Server) passkeyRegister(q *request) error {
	var body struct {
		CeremonyID string          `json:"ceremony_id"`
		Name       string          `json:"name"`
		Credential json.RawMessage `json:"credential"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	if err := q.requireRecent(); err != nil {
		return err
	}
	name := strings.TrimSpace(body.Name)
	if name == "" || len(name) > 60 {
		return errField("name", "Use 1 to 60 characters.")
	}
	wa, err := s.relyingParty(q)
	if err != nil {
		return err
	}
	data, err := s.takeCeremony(q, body.CeremonyID, "register", &q.sess.User.ID, nil)
	if err != nil {
		return err
	}
	parsed, err := protocol.ParseCredentialCreationResponseBody(bytes.NewReader(body.Credential))
	if err != nil {
		return errField("credential", "The passkey could not be read.")
	}
	credential, err := wa.CreateCredential(passkeyUser{user: q.sess.User}, data, parsed)
	if err != nil {
		s.log.Info("passkey registration refused", "request_id", q.id, "error", err.Error())
		return errField("credential", "The passkey could not be verified.")
	}
	raw, err := json.Marshal(credential)
	if err != nil {
		return err
	}
	out := passkey{ID: uuid.Must(uuid.NewV7()), Name: name, CreatedAt: s.now()}
	err = s.tx(q.ctx(), func(tx pgx.Tx) error {
		if err := q.stillSignedIn(tx); err != nil {
			return err
		}
		if _, err := tx.Exec(q.ctx(), `INSERT INTO passkeys (id, user_id, name, credential_id, credential, created_at) VALUES ($1,$2,$3,$4,$5,$6)`,
			out.ID, q.sess.User.ID, name, credential.ID, raw, out.CreatedAt); err != nil {
			if isUnique(err) {
				return errConflict("PASSKEY_EXISTS", "This passkey is already added.")
			}
			return err
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "account.passkey_added", Metadata: map[string]string{"passkey": name}}))
	})
	if err != nil {
		return err
	}
	return q.json(http.StatusCreated, out)
}

func (s *Server) deletePasskey(q *request) error {
	id, err := q.pathID()
	if err != nil {
		return err
	}
	if err := q.requireRecent(); err != nil {
		return err
	}
	return s.tx(q.ctx(), func(tx pgx.Tx) error {
		var name string
		if err := tx.QueryRow(q.ctx(), `DELETE FROM passkeys WHERE id=$1 AND user_id=$2 RETURNING name`, id, q.sess.User.ID).Scan(&name); isNoRows(err) {
			return errNotFound
		} else if err != nil {
			return err
		}
		if err := s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "account.passkey_removed", Metadata: map[string]string{"passkey": name}})); err != nil {
			return err
		}
		return q.noContent()
	})
}

// refusedAssertion says why a passkey's answer does not count, or "" when it does. err is what
// the library found.
func refusedAssertion(credential *webauthn.Credential, err error) string {
	switch {
	case err != nil:
		return err.Error()
	case credential.Authenticator.CloneWarning:
		return "the passkey's counter went backwards"
	case !credential.Flags.UserVerified:
		return "the person was not verified"
	}
	return ""
}

// savePasskeyUse stores the passkey's new counter and the time. It gives false when the
// passkey was removed since it was read: then its answer does not count any more.
func savePasskeyUse(ctx context.Context, tx pgx.Tx, userID uuid.UUID, credential *webauthn.Credential, now time.Time) (bool, error) {
	raw, err := json.Marshal(credential)
	if err != nil {
		return false, err
	}
	// The person first, then the passkey: the same order as everywhere else.
	if _, err := tx.Exec(ctx, `SELECT 1 FROM users WHERE id=$1 FOR UPDATE`, userID); err != nil {
		return false, err
	}
	tag, err := tx.Exec(ctx, `UPDATE passkeys SET credential=$3, last_used_at=$4 WHERE credential_id=$1 AND user_id=$2`, credential.ID, userID, raw, now)
	return err == nil && tag.RowsAffected() == 1, err
}

// passkeySignInOptions starts a sign-in without a username: the passkey itself says who
// it belongs to.
func (s *Server) passkeySignInOptions(q *request) error {
	wa, err := s.relyingParty(q)
	if err != nil {
		return err
	}
	options, data, err := wa.BeginDiscoverableLogin(webauthn.WithUserVerification(protocol.VerificationRequired))
	if err != nil {
		return err
	}
	id, err := s.saveCeremony(q, "sign_in", nil, nil, data)
	if err != nil {
		return err
	}
	return q.json(http.StatusOK, map[string]any{"ceremony_id": id, "options": options.Response})
}

func (s *Server) passkeySignIn(q *request) error {
	var body struct {
		CeremonyID string          `json:"ceremony_id"`
		Credential json.RawMessage `json:"credential"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	now, ipKey := s.now(), "login-ip:"+q.ip
	if wait, blocked := s.limiter.blocked(ipKey, now); blocked {
		return errRateLimited(wait)
	}
	refuse := func(reason string) error {
		s.limiter.fail(ipKey, now)
		if err := s.audit(q.ctx(), s.db, auditEntry{Event: "auth.login", Outcome: "failure",
			Metadata: map[string]string{"ip": q.ip, "method": "passkey"}}); err != nil {
			return err
		}
		s.log.Info("passkey sign-in refused", "request_id", q.id, "reason", reason)
		return errBadCredentials
	}
	wa, err := s.relyingParty(q)
	if err != nil {
		return err
	}
	data, err := s.takeCeremony(q, body.CeremonyID, "sign_in", nil, nil)
	if err != nil {
		return err
	}
	parsed, err := protocol.ParseCredentialRequestResponseBody(bytes.NewReader(body.Credential))
	if err != nil {
		return refuse("unreadable")
	}
	var found user
	_, credential, err := wa.ValidatePasskeyLogin(func(rawID, userHandle []byte) (webauthn.User, error) {
		var stored []byte
		u, err := scanUser(s.db.QueryRow(q.ctx(), `SELECT `+userColumns+`, p.credential FROM passkeys p JOIN users u ON u.id = p.user_id
			WHERE p.credential_id=$1 AND u.status='active' AND u.tenant_id=$2`, rawID, s.tenantID), &stored)
		if err != nil {
			return nil, err
		}
		if !bytes.Equal(userHandle, u.ID[:]) {
			return nil, errBadCredentials
		}
		var c webauthn.Credential
		if err := json.Unmarshal(stored, &c); err != nil {
			return nil, err
		}
		found = u
		return passkeyUser{user: u, credentials: []webauthn.Credential{c}}, nil
	}, data, parsed)
	if reason := refusedAssertion(credential, err); reason != "" {
		return refuse(reason)
	}
	token := secure.NewToken()
	st := s.set()
	sess := webSession{ID: uuid.Must(uuid.NewV7()), CSRF: secure.NewToken(), User: found, VerifiedAt: &now}
	err = s.tx(q.ctx(), func(tx pgx.Tx) error {
		if saved, err := savePasskeyUse(q.ctx(), tx, found.ID, credential, now); err != nil {
			return err
		} else if !saved {
			return errBadCredentials
		}
		if _, err := tx.Exec(q.ctx(), `INSERT INTO web_sessions (id, user_id, token_hash, csrf_token, mfa_pending, created_at, last_seen_at, idle_expires_at, expires_at, ip, user_agent, verified_at)
			VALUES ($1,$2,$3,$4,false,$5,$5,$6,$7,$8,$9,$5)`, sess.ID, found.ID, secure.HashToken(token), sess.CSRF,
			now, now.Add(st.sessionIdle()), now.Add(st.sessionMax()), q.ip, truncate(q.r.UserAgent(), 256)); err != nil {
			return err
		}
		return s.finishLogin(q.ctx(), tx, &sess, q.ip, "passkey")
	})
	if err == errBadCredentials {
		return refuse("the passkey was removed")
	} else if err != nil {
		return err
	}
	s.setCookie(q, token, st.sessionMax())
	return q.json(http.StatusOK, sess.state())
}
