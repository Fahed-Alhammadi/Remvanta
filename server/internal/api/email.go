package api

import (
	"context"
	"crypto/tls"
	"encoding/base64"
	"errors"
	"fmt"
	"mime"
	"mime/quotedprintable"
	"net"
	"net/http"
	"net/mail"
	"net/smtp"
	"net/textproto"
	"net/url"
	"strconv"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/secure"
)

// Email, through the owner's own mail server. It is off until one is set in Settings. It carries invitations and
// links for a new password, and nothing about computers or sessions.

const (
	passwordResetTTL = 30 * time.Minute
	// How soon another link is sent to the same person, and how many may be open at once.
	passwordResetEvery = 2 * time.Minute
	passwordResetMost  = 3
	mailTimeout        = 20 * time.Second
)

type emailSettings struct {
	Host     string `json:"host"`
	Port     int    `json:"port"`
	Security string `json:"security"` // tls, starttls or none
	Username string `json:"username"`
	From     string `json:"from"`
	// Address is this server as a browser reaches it. Links in emails begin with it: what a request says about
	// its own address could have been made up by whoever sent it.
	Address string `json:"address"`
	// Sealed is the password, readable only with this server's key. It never leaves the server.
	Sealed string `json:"sealed,omitempty"`
}

func (e *emailSettings) on() bool { return e.Host != "" }

// emailInput is what the page sends. Without `password` the stored one stays.
type emailInput struct {
	Host     string  `json:"host"`
	Port     int     `json:"port"`
	Security string  `json:"security"`
	Username string  `json:"username"`
	From     string  `json:"from"`
	Address  string  `json:"address"`
	Password *string `json:"password"`
}

// checkEmail makes settings of what was typed, over the ones there were.
func (s *Server) checkEmail(in emailInput, was emailSettings, fields map[string]string) emailSettings {
	e := emailSettings{Host: strings.ToLower(strings.TrimSpace(in.Host)), Port: in.Port, Security: in.Security, Username: strings.TrimSpace(in.Username),
		From: strings.TrimSpace(in.From), Address: strings.TrimRight(strings.TrimSpace(in.Address), "/")}
	if e.Host == "" {
		// Somebody fills it in and forgot the most important field: what they typed must not be lost without a word.
		if was.Host == "" && (e.Username != "" || e.From != "" || in.Password != nil && *in.Password != "") {
			fields["host"] = "Type the name of your mail server too."
		}
		// Turned off: nothing of it is kept.
		return emailSettings{Port: 587, Security: "starttls"}
	}
	if len(e.Host) > 253 || strings.ContainsAny(e.Host, " /@?#\r\n") || strings.Contains(e.Host, ":") && net.ParseIP(e.Host) == nil {
		fields["host"] = "Use the name of the mail server, without a port."
	}
	between(fields, "port", e.Port, 1, 65535)
	if e.Security != "tls" && e.Security != "starttls" && e.Security != "none" {
		fields["security"] = "Must be tls, starttls or none."
	}
	if len(e.Username) > 254 || strings.ContainsAny(e.Username, "\r\n\x00") {
		fields["username"] = "Not a valid username."
	}
	if from, err := mail.ParseAddress(e.From); err != nil || len(e.From) > 254 || strings.ContainsAny(e.From, "\r\n") || from.Address == "" {
		fields["from"] = "Use an address, or a name and an address: Remvanta <remvanta@example.com>."
	}
	if u, err := url.Parse(e.Address); err != nil || (u.Scheme != "https" && u.Scheme != "http") || u.Host == "" || u.User != nil || u.Path != "" || u.RawQuery != "" || u.Fragment != "" || len(e.Address) > 300 {
		fields["address"] = "Use the address of this server as you type it in a browser."
	}
	if in.Password != nil {
		if len(*in.Password) > 1024 || strings.ContainsAny(*in.Password, "\r\n\x00") {
			fields["password"] = "Not a valid password."
		} else if *in.Password != "" {
			e.Sealed = base64.StdEncoding.EncodeToString(s.sealer.Seal("smtp", []byte(*in.Password)))
		}
	} else if was.Sealed != "" {
		// A stored password goes only where it was meant to go: else whoever may change this could have it sent
		// to a server of their own.
		if e.Host != was.Host || e.Port != was.Port || e.Security != was.Security || e.Username != was.Username {
			fields["password"] = "Type the password again: the mail server or the username changed."
		}
		e.Sealed = was.Sealed
	}
	if e.Security == "none" && e.Sealed != "" {
		fields["security"] = "A password is sent only over an encrypted connection."
	}
	if e.Sealed != "" && e.Username == "" {
		fields["username"] = "A password needs a username."
	}
	return e
}

// shownEmail is what a page may read of it.
func shownEmail(e emailSettings) map[string]any {
	return map[string]any{"host": e.Host, "port": e.Port, "security": e.Security, "username": e.Username, "from": e.From, "address": e.Address, "password_set": e.Sealed != ""}
}

// sendMail gives one plain text message to the mail server. `to` is one address.
func (s *Server) sendMail(ctx context.Context, e emailSettings, to, subject, text string) error {
	from, err := mail.ParseAddress(e.From)
	if err != nil {
		return err
	}
	if _, err := mail.ParseAddress(to); err != nil || strings.ContainsAny(to, "\r\n") {
		return errors.New("the address of the person is not valid")
	}
	password := ""
	if e.Sealed != "" {
		sealed, err := base64.StdEncoding.DecodeString(e.Sealed)
		if err != nil {
			return errors.New("the stored password cannot be read: type it again")
		}
		plain, err := s.sealer.Open("smtp", sealed)
		if err != nil {
			return errors.New("the stored password cannot be read: type it again")
		}
		password = string(plain)
	}
	ctx, cancel := context.WithTimeout(ctx, mailTimeout)
	defer cancel()
	conn, err := (&net.Dialer{}).DialContext(ctx, "tcp", net.JoinHostPort(e.Host, strconv.Itoa(e.Port)))
	if err != nil {
		return err
	}
	defer conn.Close() //nolint:errcheck
	if until, ok := ctx.Deadline(); ok {
		conn.SetDeadline(until) //nolint:errcheck
	}
	secured := &tls.Config{ServerName: e.Host, MinVersion: tls.VersionTLS12, RootCAs: s.mailRoots}
	if e.Security == "tls" {
		conn = tls.Client(conn, secured)
	}
	client, err := smtp.NewClient(conn, e.Host)
	if err != nil {
		return err
	}
	defer client.Close() //nolint:errcheck
	// Not this machine's name, which nobody else needs to know.
	if err := client.Hello("remvanta"); err != nil {
		return err
	}
	if e.Security == "starttls" {
		// Never quietly without: somebody in between could have taken the offer out.
		if ok, _ := client.Extension("STARTTLS"); !ok {
			return errors.New("the mail server does not offer STARTTLS on this port")
		}
		if err := client.StartTLS(secured); err != nil {
			return err
		}
	}
	if e.Username != "" && password != "" {
		if err := client.Auth(smtp.PlainAuth("", e.Username, password, e.Host)); err != nil {
			return err
		}
	}
	if err := client.Mail(from.Address); err != nil {
		return err
	}
	if err := client.Rcpt(to); err != nil {
		return err
	}
	w, err := client.Data()
	if err != nil {
		return err
	}
	host := from.Address[strings.LastIndex(from.Address, "@")+1:]
	fmt.Fprintf(w, "From: %s\r\nTo: %s\r\nSubject: %s\r\nDate: %s\r\nMessage-ID: <%s@%s>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\nAuto-Submitted: auto-generated\r\n\r\n", //nolint:errcheck
		from.String(), (&mail.Address{Address: to}).String(), mime.QEncoding.Encode("utf-8", strings.Join(strings.Fields(subject), " ")),
		s.now().Format(time.RFC1123Z), uuid.NewString(), host)
	body := quotedprintable.NewWriter(w)
	if _, err := body.Write([]byte(strings.ReplaceAll(text, "\n", "\r\n"))); err != nil {
		return err
	}
	if err := body.Close(); err != nil {
		return err
	}
	if err := w.Close(); err != nil {
		return err
	}
	client.Quit() //nolint:errcheck
	return nil
}

// whyNoMail says in one line why a message did not go out. It is shown to owners and admins only.
func whyNoMail(err error) string {
	var unknown *net.DNSError
	var certificate *tls.CertificateVerificationError
	switch {
	case errors.As(err, &unknown):
		return "The mail server's name is not known."
	case errors.As(err, &certificate):
		return "The mail server's certificate is not valid for this name."
	case errors.Is(err, context.DeadlineExceeded) || isTimeout(err):
		return "The mail server did not answer in time. Check the name, the port and the kind of encryption."
	}
	// Only what a mail server said. Another program behind that address would be quoted here too.
	var answer *textproto.Error
	if !errors.As(err, &answer) {
		if strings.HasPrefix(err.Error(), "the ") {
			return "It was not sent: " + err.Error() + "."
		}
		return "No mail server answered there as expected. Check the name, the port and the kind of encryption."
	}
	said := strings.Map(func(c rune) rune {
		if c < ' ' || c == 0x7f {
			return ' '
		}
		return c
	}, answer.Error())
	return "The mail server did not take the message: " + truncate(said, 200)
}

func isTimeout(err error) bool {
	var timeout net.Error
	return errors.As(err, &timeout) && timeout.Timeout()
}

// testEmail sends one message to the person who asks, with the settings that are stored.
func (s *Server) testEmail(q *request) error {
	st := s.set()
	if !st.Email.on() {
		return errConflict("EMAIL_OFF", "Save a mail server first.")
	}
	if q.sess.User.Email == nil {
		return errConflict("NO_ADDRESS", "Your account has no email address. Add one on your Account page.")
	}
	if err := q.requireRecent(); err != nil {
		return err
	}
	key := "test-mail:" + q.sess.User.ID.String()
	if wait, blocked := s.limiter.blocked(key, s.now()); blocked {
		return errRateLimited(wait)
	}
	s.limiter.fail(key, s.now())
	text := "This is a test from your Remvanta server at " + st.Email.Address + ".\n\nEmail works.\n"
	if err := s.sendMail(q.ctx(), st.Email, *q.sess.User.Email, "Test from Remvanta", text); err != nil {
		s.log.Warn("the test email was not sent", "error", err.Error())
		return &apiError{Status: http.StatusBadGateway, Code: "EMAIL_FAILED", Message: whyNoMail(err)}
	}
	return q.json(http.StatusOK, map[string]any{"to": *q.sess.User.Email})
}

// mailInvitation sends the link to somebody who was just invited. It says why when that did not work: the link is
// on the page all the same.
func (s *Server) mailInvitation(ctx context.Context, invited user, token string, expires time.Time) (bool, string) {
	st := s.set()
	if !st.Email.on() || invited.Email == nil {
		return false, ""
	}
	text := fmt.Sprintf("Hello %s,\n\nyou are invited to %s on Remvanta. Open this link and choose a password:\n\n%s/invite#%s/%s\n\nYour username is %s. The link works once, until %s.\n",
		greeting(invited), st.Organization, st.Email.Address, token, invited.Username, invited.Username, expires.UTC().Format("2 January 2006, 15:04 UTC"))
	if err := s.sendMail(ctx, st.Email, *invited.Email, "Your invitation to "+st.Organization, text); err != nil {
		s.log.Warn("an invitation was not sent by email", "error", err.Error())
		return false, whyNoMail(err)
	}
	return true, ""
}

// mailPasswordLink sends the link an owner or admin made for somebody who cannot sign in any more.
func (s *Server) mailPasswordLink(ctx context.Context, u user, token string, expires time.Time) (bool, string) {
	st := s.set()
	if !st.Email.on() || u.Email == nil {
		return false, ""
	}
	text := fmt.Sprintf("Hello %s,\n\nhere is a link to choose a new password for your account %s at %s on Remvanta:\n\n%s/new-password#%s\n\nIt works once, until %s. Your second step stays as it is.\n",
		greeting(u), u.Username, st.Organization, st.Email.Address, token, expires.UTC().Format("2 January 2006, 15:04 UTC"))
	if err := s.sendMail(ctx, st.Email, *u.Email, "A new password for Remvanta", text); err != nil {
		s.log.Warn("a link for a new password was not sent by email", "error", err.Error())
		return false, whyNoMail(err)
	}
	return true, ""
}

func greeting(u user) string {
	if u.FirstName != "" {
		return u.FirstName
	}
	return u.Username
}

// forgotPassword is public. Its answer is the same for everyone, and comes before anything is looked up, so it
// does not tell who has an account here.
func (s *Server) forgotPassword(q *request) error {
	var body struct {
		Identifier string `json:"identifier"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	if !s.set().Email.on() {
		return errConflict("EMAIL_OFF", "This server does not send email.")
	}
	key := "forgot-ip:" + q.ip
	if wait, blocked := s.limiter.blocked(key, s.now()); blocked {
		return errRateLimited(wait)
	}
	s.limiter.fail(key, s.now())
	identifier := strings.ToLower(strings.TrimSpace(body.Identifier))
	if identifier != "" && len(identifier) <= 254 {
		select {
		case s.mailing <- struct{}{}:
			ctx, ip := context.WithoutCancel(q.ctx()), q.ip
			go func() {
				defer func() { <-s.mailing }()
				if err := s.mailPasswordReset(ctx, identifier, ip); err != nil {
					s.log.Warn("a link for a new password was not sent", "error", err.Error())
				}
			}()
		default:
			return errRateLimited(time.Minute)
		}
	}
	return q.noContent()
}

func (s *Server) mailPasswordReset(ctx context.Context, identifier, ip string) error {
	ctx, cancel := context.WithTimeout(ctx, 2*mailTimeout)
	defer cancel()
	st, now := s.set(), s.now()
	token := secure.NewToken()
	var u user
	err := s.tx(ctx, func(tx pgx.Tx) error {
		var err error
		u, err = scanUser(tx.QueryRow(ctx, `SELECT `+userColumns+` FROM users u
			WHERE u.tenant_id=$1 AND (u.username=$2 OR lower(u.email)=$2) AND u.status='active' AND u.email IS NOT NULL FOR UPDATE`, s.tenantID, identifier))
		if err != nil {
			return err
		}
		if _, err := tx.Exec(ctx, `DELETE FROM password_resets WHERE user_id=$1 AND expires_at <= $2`, u.ID, now); err != nil {
			return err
		}
		tag, err := tx.Exec(ctx, `INSERT INTO password_resets (user_id, token_hash, created_at, expires_at)
			SELECT $1,$2,$3,$4 WHERE (SELECT count(*) FROM password_resets WHERE user_id=$1) < $6
			AND NOT EXISTS (SELECT 1 FROM password_resets WHERE user_id=$1 AND created_at > $5)`,
			u.ID, secure.HashToken(token), now, now.Add(passwordResetTTL), now.Add(-passwordResetEvery), passwordResetMost)
		if err != nil {
			return err
		}
		if tag.RowsAffected() == 0 {
			return pgx.ErrNoRows // one went out a moment ago, or enough are open
		}
		return s.audit(ctx, tx, auditEntry{Event: "auth.reset_link", Outcome: "success", ActorID: &u.ID, ActorName: u.Username, Metadata: map[string]string{"ip": ip}})
	})
	if isNoRows(err) {
		return nil
	} else if err != nil {
		return err
	}
	text := fmt.Sprintf("Hello %s,\n\nsomebody asked for a new password for your account %s on Remvanta. If that was you, open this link:\n\n%s/new-password#%s\n\nIt works once, for 30 minutes. Your second step stays as it is.\n\nIf it was not you, do nothing: your password stays the same.\n",
		greeting(u), u.Username, st.Email.Address, token)
	return s.sendMail(ctx, st.Email, *u.Email, "A new password for Remvanta", text)
}

// resetPassword is public: the token from the email is the proof. Unlike an owner's reset on the server itself it
// leaves the second step alone, so an email alone never opens an account that has one.
func (s *Server) resetPassword(q *request) error {
	var body struct {
		Token    string `json:"token"`
		Password string `json:"password"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	if len(body.Password) < minPasswordLength || len(body.Password) > 1024 {
		return errField("password", "Use at least 12 characters.")
	}
	now, key := s.now(), "reset-ip:"+q.ip
	token := secure.HashToken(body.Token)
	var known bool
	if err := s.db.QueryRow(q.ctx(), `SELECT EXISTS (SELECT 1 FROM password_resets WHERE token_hash=$1 AND expires_at > $2)`, token, now).Scan(&known); err != nil {
		return err
	}
	if !known {
		if wait, blocked := s.limiter.blocked(key, now); blocked {
			return errRateLimited(wait)
		}
		s.limiter.fail(key, now)
		return errResetInvalid
	}
	hash := secure.HashPassword(body.Password, s.cfg.PasswordParams)
	var u user
	if err := s.inTx(q.ctx(), func(tx pgx.Tx, out *outbox) error {
		// The person first, then the link: the same order as everywhere else.
		if _, err := tx.Exec(q.ctx(), `SELECT 1 FROM users WHERE id=(SELECT user_id FROM password_resets WHERE token_hash=$1) FOR UPDATE`, token); err != nil {
			return err
		}
		var id uuid.UUID
		err := tx.QueryRow(q.ctx(), `DELETE FROM password_resets WHERE token_hash=$1 AND expires_at > $2 RETURNING user_id`, token, now).Scan(&id)
		if isNoRows(err) {
			return errResetInvalid
		} else if err != nil {
			return err
		}
		u, err = scanUser(tx.QueryRow(q.ctx(), `UPDATE users AS u SET password_hash=$2, updated_at=$3 WHERE u.id=$1 AND u.tenant_id=$4 AND u.status='active' RETURNING `+userColumns,
			id, hash, now, s.tenantID))
		if isNoRows(err) {
			return errResetInvalid
		} else if err != nil {
			return err
		}
		for _, sql := range []string{
			`DELETE FROM password_resets WHERE user_id=$1`, // the other open links
			`DELETE FROM webauthn_ceremonies WHERE user_id=$1`,
		} {
			if _, err := tx.Exec(q.ctx(), sql, id); err != nil {
				return err
			}
		}
		if _, err := tx.Exec(q.ctx(), `UPDATE web_sessions SET revoked_at=$2 WHERE user_id=$1 AND revoked_at IS NULL`, id, now); err != nil {
			return err
		}
		if err := s.revokeAppTokens(q.ctx(), tx, id); err != nil {
			return err
		}
		if err := s.revokeSessions(q.ctx(), tx, out, "user_changed", `s.user_id=$2`, id); err != nil {
			return err
		}
		return s.audit(q.ctx(), tx, auditEntry{Event: "auth.reset", Outcome: "success", ActorID: &id, ActorName: u.Username, Metadata: map[string]string{"ip": q.ip}})
	}); err != nil {
		return err
	}
	// Whoever tried an old password too often can sign in now.
	s.limiter.reset("login-id:" + u.Username)
	if u.Email != nil {
		s.limiter.reset("login-id:" + strings.ToLower(*u.Email))
	}
	return q.noContent()
}
