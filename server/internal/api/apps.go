package api

import (
	"context"
	"crypto/sha256"
	"encoding/base64"
	"net"
	"net/http"
	"net/url"
	"regexp"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/secure"
)

// Sign-in of a desktop app. The app never sees the password: it opens the system browser
// at /authorize, the person signs in to the console there and allows the app, and the
// browser hands a one-time code to the app on a loopback address. The app trades the code
// (with its PKCE verifier) for a short access token and a refresh token.
//
// An app sends its access token in the X-Remvanta-Access-Token header. Authorization stays
// free for the device token, because asking for a session needs both.

const (
	appClientID     = "remvanta-desktop"
	appCodeTTL      = time.Minute
	appAccessTTL    = 15 * time.Minute
	appRefreshTTL   = 30 * 24 * time.Hour // unused for this long: sign in again
	appFamilyTTL    = 90 * 24 * time.Hour // a sign-in never lasts longer than this
	accessHeader    = "X-Remvanta-Access-Token"
	accessPrefix    = "rva_"
	refreshPrefix   = "rvr_"
	maxAppNameBytes = 60
)

var challengePattern = regexp.MustCompile(`^[A-Za-z0-9_-]{43}$`)

// loopbackRedirect accepts only http on 127.0.0.1 or [::1] with a port: an address that
// never leaves the person's own computer.
func loopbackRedirect(raw string) bool {
	u, err := url.Parse(raw)
	if err != nil || u.Scheme != "http" || u.User != nil || u.Fragment != "" || u.Port() == "" {
		return false
	}
	ip := net.ParseIP(u.Hostname())
	return ip != nil && ip.IsLoopback() && u.Hostname() != "localhost"
}

func (s *Server) appAuthorize(q *request) error {
	var body struct {
		ClientID            string `json:"client_id"`
		RedirectURI         string `json:"redirect_uri"`
		CodeChallenge       string `json:"code_challenge"`
		CodeChallengeMethod string `json:"code_challenge_method"`
		State               string `json:"state"`
		AppName             string `json:"app_name"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	fields := map[string]string{}
	if body.ClientID != appClientID {
		fields["client_id"] = "Unknown app."
	}
	if !loopbackRedirect(body.RedirectURI) {
		fields["redirect_uri"] = "Must be an http address on 127.0.0.1 or [::1] with a port."
	}
	if body.CodeChallengeMethod != "S256" || !challengePattern.MatchString(body.CodeChallenge) {
		fields["code_challenge"] = "Send an S256 challenge."
	}
	if body.State == "" || len(body.State) > 200 {
		fields["state"] = "Send a state of 1 to 200 characters."
	}
	name := strings.TrimSpace(body.AppName)
	if name == "" {
		name = "Remvanta app"
	}
	if len(name) > maxAppNameBytes {
		fields["app_name"] = "Use at most 60 characters."
	}
	if len(fields) > 0 {
		return errInvalid("Some values are not valid.", fields)
	}
	if q.sess.Native {
		return errForbidden
	}
	// A stolen browser session must not be enough to mint a sign-in that lasts for months.
	if err := q.requireRecent(); err != nil {
		return err
	}
	code := secure.NewToken()
	err := s.tx(q.ctx(), func(tx pgx.Tx) error {
		if err := q.stillSignedIn(tx); err != nil {
			return err
		}
		if _, err := tx.Exec(q.ctx(), `INSERT INTO app_codes (code_hash, user_id, code_challenge, redirect_uri, app_name, expires_at) VALUES ($1,$2,$3,$4,$5,$6)`,
			secure.HashToken(code), q.sess.User.ID, body.CodeChallenge, body.RedirectURI, name, s.now().Add(appCodeTTL)); err != nil {
			return err
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "auth.app_allowed", Metadata: map[string]string{"app": name}}))
	})
	if err != nil {
		return err
	}
	u, _ := url.Parse(body.RedirectURI)
	query := u.Query()
	query.Set("code", code)
	query.Set("state", body.State)
	u.RawQuery = query.Encode()
	return q.json(http.StatusOK, map[string]any{"redirect_to": u.String()})
}

type appTokens struct {
	AccessToken  string `json:"access_token"`
	TokenType    string `json:"token_type"`
	ExpiresIn    int    `json:"expires_in"`
	RefreshToken string `json:"refresh_token"`
}

var errBadGrant = &apiError{Status: http.StatusBadRequest, Code: "INVALID_GRANT", Message: "The code or token is not valid. Sign in again."}

// issueTokens stores a new pair in the family and returns it.
func (s *Server) issueTokens(ctx context.Context, tx pgx.Tx, family, userID uuid.UUID, app, ip string, familyCreated, familyExpires time.Time) (appTokens, error) {
	now := s.now()
	access, refresh := accessPrefix+secure.NewToken(), refreshPrefix+secure.NewToken()
	refreshExpires := now.Add(appRefreshTTL)
	if refreshExpires.After(familyExpires) {
		refreshExpires = familyExpires
	}
	_, err := tx.Exec(ctx, `INSERT INTO app_tokens (id, family_id, user_id, app_name, access_hash, access_expires_at, refresh_hash, refresh_expires_at,
		family_expires_at, family_created_at, created_at, ip) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)`,
		uuid.Must(uuid.NewV7()), family, userID, app, secure.HashToken(access), now.Add(appAccessTTL), secure.HashToken(refresh), refreshExpires,
		familyExpires, familyCreated, now, ip)
	return appTokens{AccessToken: access, TokenType: "Bearer", ExpiresIn: int(appAccessTTL.Seconds()), RefreshToken: refresh}, err
}

func (s *Server) appToken(q *request) error {
	var body struct {
		GrantType    string `json:"grant_type"`
		ClientID     string `json:"client_id"`
		Code         string `json:"code"`
		CodeVerifier string `json:"code_verifier"`
		RedirectURI  string `json:"redirect_uri"`
		RefreshToken string `json:"refresh_token"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	now, key := s.now(), "app-token:"+q.ip
	if wait, blocked := s.limiter.blocked(key, now); blocked {
		return errRateLimited(wait)
	}
	var out appTokens
	var refused bool // the answer is a refusal, and what was stored about it stays
	err := s.tx(q.ctx(), func(tx pgx.Tx) error {
		switch body.GrantType {
		case "authorization_code":
			// The person's row is locked before the code is taken. A reset of that person either
			// comes first and has removed the code, or waits and then ends the new sign-in.
			hash := secure.HashToken(body.Code)
			var userID uuid.UUID
			var name, challenge, redirect, app string
			err := tx.QueryRow(q.ctx(), `SELECT id, username FROM users WHERE id=(SELECT user_id FROM app_codes WHERE code_hash=$1) AND status='active' FOR SHARE`,
				hash).Scan(&userID, &name)
			if isNoRows(err) {
				return errBadGrant
			} else if err != nil {
				return err
			}
			// Deleting the row is what makes a code work once.
			err = tx.QueryRow(q.ctx(), `DELETE FROM app_codes WHERE code_hash=$1 AND expires_at > $2 RETURNING code_challenge, redirect_uri, app_name`,
				hash, now).Scan(&challenge, &redirect, &app)
			if isNoRows(err) {
				return errBadGrant
			} else if err != nil {
				return err
			}
			sum := sha256.Sum256([]byte(body.CodeVerifier))
			if body.ClientID != appClientID || redirect != body.RedirectURI || len(body.CodeVerifier) < 43 || len(body.CodeVerifier) > 128 ||
				!secure.Equal([]byte(base64.RawURLEncoding.EncodeToString(sum[:])), []byte(challenge)) {
				refused = true // no error, so that a wrong guess at the verifier spends the code as well
				return nil
			}
			if out, err = s.issueTokens(q.ctx(), tx, uuid.Must(uuid.NewV7()), userID, app, q.ip, now, now.Add(appFamilyTTL)); err != nil {
				return err
			}
			return s.audit(q.ctx(), tx, auditEntry{Event: "auth.login", Outcome: "success", ActorID: &userID, ActorName: name,
				Metadata: map[string]string{"ip": q.ip, "method": "app", "app": app}})
		case "refresh_token":
			var id, family, userID uuid.UUID
			var app string
			var used, revoked *time.Time
			var refreshExpires, familyExpires, familyCreated time.Time
			// The person first, then the token: the same order as everywhere else.
			if _, err := tx.Exec(q.ctx(), `SELECT 1 FROM users WHERE id=(SELECT user_id FROM app_tokens WHERE refresh_hash=$1) FOR SHARE`, secure.HashToken(body.RefreshToken)); err != nil {
				return err
			}
			err := tx.QueryRow(q.ctx(), `SELECT t.id, t.family_id, t.user_id, t.app_name, t.used_at, t.revoked_at, t.refresh_expires_at, t.family_expires_at, t.family_created_at
				FROM app_tokens t JOIN users u ON u.id = t.user_id WHERE t.refresh_hash=$1 AND u.status='active' FOR UPDATE OF t`,
				secure.HashToken(body.RefreshToken)).Scan(&id, &family, &userID, &app, &used, &revoked, &refreshExpires, &familyExpires, &familyCreated)
			if isNoRows(err) {
				return errBadGrant
			} else if err != nil {
				return err
			}
			if revoked != nil || !refreshExpires.After(now) || !familyExpires.After(now) {
				return errBadGrant
			}
			if used != nil {
				// A refresh token is used once. Seeing it again means a copy exists, so
				// every token of this sign-in stops working.
				refused = true
				if _, err := tx.Exec(q.ctx(), `UPDATE app_tokens SET revoked_at=$2 WHERE family_id=$1 AND revoked_at IS NULL`, family, now); err != nil {
					return err
				}
				return s.audit(q.ctx(), tx, auditEntry{Event: "auth.app_token_reused", Outcome: "denied", ActorID: &userID,
					Metadata: map[string]string{"ip": q.ip, "app": app}})
			}
			if _, err := tx.Exec(q.ctx(), `UPDATE app_tokens SET used_at=$2 WHERE id=$1`, id, now); err != nil {
				return err
			}
			out, err = s.issueTokens(q.ctx(), tx, family, userID, app, q.ip, familyCreated, familyExpires)
			return err
		}
		return errField("grant_type", "Use authorization_code or refresh_token.")
	})
	if err == errBadGrant || refused {
		s.limiter.fail(key, now)
	}
	if err != nil {
		return err
	}
	if refused {
		return errBadGrant
	}
	return q.json(http.StatusOK, out)
}

// loadAppSession finds the user for an app's access token.
func (s *Server) loadAppSession(q *request, token string) (*webSession, error) {
	if !strings.HasPrefix(token, accessPrefix) {
		return nil, errUnauthenticated
	}
	now := s.now()
	sess := webSession{Native: true}
	var err error
	// VerifiedAt is when this app was signed in: that took a fresh proof in the browser.
	var signedIn time.Time
	sess.VerifiedAt = &signedIn
	sess.User, err = scanUser(s.db.QueryRow(q.ctx(), `SELECT `+userColumns+`, t.family_id, t.family_created_at FROM app_tokens t JOIN users u ON u.id = t.user_id
		WHERE t.access_hash=$1 AND t.revoked_at IS NULL AND t.access_expires_at > $2 AND t.family_expires_at > $2
		  AND u.status='active' AND u.tenant_id=$3`, secure.HashToken(token), now, s.tenantID), &sess.ID, &signedIn)
	if isNoRows(err) {
		return nil, errUnauthenticated
	}
	return &sess, err
}

// revokeAppTokens ends every app sign-in of a user. It runs wherever the user's browser
// sessions are ended for a security reason.
func (s *Server) revokeAppTokens(ctx context.Context, q querier, userID uuid.UUID) error {
	// A code that waits to be exchanged would become a new sign-in a moment later.
	if _, err := q.Exec(ctx, `DELETE FROM app_codes WHERE user_id=$1`, userID); err != nil {
		return err
	}
	_, err := q.Exec(ctx, `UPDATE app_tokens SET revoked_at=$2 WHERE user_id=$1 AND revoked_at IS NULL`, userID, s.now())
	return err
}

type appSignIn struct {
	ID         uuid.UUID `json:"id"`
	AppName    string    `json:"app_name"`
	CreatedAt  time.Time `json:"created_at"`
	LastUsedAt time.Time `json:"last_used_at"`
	ExpiresAt  time.Time `json:"expires_at"`
}

// listApps shows where the user is signed in with a desktop app: one entry per sign-in.
func (s *Server) listApps(q *request) error {
	now := s.now()
	rows, err := s.db.Query(q.ctx(), `SELECT family_id, min(app_name), min(family_created_at), max(created_at), min(family_expires_at)
		FROM app_tokens WHERE user_id=$1 GROUP BY family_id
		HAVING bool_and(revoked_at IS NULL) AND max(refresh_expires_at) > $2 AND min(family_expires_at) > $2 ORDER BY family_id`, q.sess.User.ID, now)
	if err != nil {
		return err
	}
	items, err := pgx.CollectRows(rows, func(row pgx.CollectableRow) (appSignIn, error) {
		var a appSignIn
		return a, row.Scan(&a.ID, &a.AppName, &a.CreatedAt, &a.LastUsedAt, &a.ExpiresAt)
	})
	if err != nil {
		return err
	}
	return q.json(http.StatusOK, map[string]any{"items": items, "next_cursor": nil})
}

// revokeApp signs one app out. The app itself may do this with its own token (id "current").
func (s *Server) revokeApp(q *request) error {
	family := q.sess.ID
	if raw := q.r.PathValue("id"); raw != "current" || !q.sess.Native {
		var err error
		if family, err = q.pathID(); err != nil {
			return err
		}
	}
	return s.tx(q.ctx(), func(tx pgx.Tx) error {
		tag, err := tx.Exec(q.ctx(), `UPDATE app_tokens SET revoked_at=$3 WHERE family_id=$1 AND user_id=$2 AND revoked_at IS NULL`, family, q.sess.User.ID, s.now())
		if err != nil {
			return err
		}
		if tag.RowsAffected() == 0 {
			return errNotFound
		}
		if err := s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "auth.app_signed_out"})); err != nil {
			return err
		}
		return q.noContent()
	})
}
