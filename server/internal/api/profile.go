package api

import (
	"bytes"
	"encoding/hex"
	"encoding/json"
	"errors"
	"image"
	_ "image/jpeg" // a picture may arrive as one
	"image/png"
	"io"
	"mime"
	"net/http"
	"net/mail"
	"strings"

	"github.com/jackc/pgx/v5"
)

// What people change about themselves: their name, their email address and their picture.

const (
	maxName = 64
	// The page makes pictures small before it sends them. This is only the limit.
	maxPictureBytes = 1 << 20
	maxPictureSide  = 512
)

// cleanName takes a name as a person typed it. Characters that are not drawn have no place in one: they could
// make one person's name look like another's.
func cleanName(name string) (string, bool) {
	name = strings.Join(strings.Fields(name), " ")
	for _, c := range name {
		if c < ' ' || c == 0x7f || c >= 0x80 && c < 0xa0 || c == 0x61c || c >= 0x200b && c <= 0x200f || c >= 0x202a && c <= 0x202e || c >= 0x2060 && c <= 0x2069 || c == 0xfeff {
			return "", false
		}
	}
	return name, len([]rune(name)) <= maxName
}

func fullName(first, last string) string { return strings.TrimSpace(first + " " + last) }

// cleanEmail gives nil for an empty address.
func cleanEmail(text string) (*string, bool) {
	text = strings.TrimSpace(text)
	if text == "" {
		return nil, true
	}
	addr, err := mail.ParseAddress(text)
	return &text, err == nil && addr.Address == text && len(text) <= 254 && !strings.ContainsAny(text, "\r\n")
}

func namesInto(fields map[string]string, first, last *string) {
	for key, name := range map[string]*string{"first_name": first, "last_name": last} {
		if name == nil {
			continue
		}
		clean, ok := cleanName(*name)
		if !ok {
			fields[key] = "At most 64 letters, without characters that cannot be seen."
		}
		*name = clean
	}
}

func (s *Server) updateAccount(q *request) error {
	var body struct {
		FirstName *string `json:"first_name"`
		LastName  *string `json:"last_name"`
		Email     *string `json:"email"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	fields := map[string]string{}
	namesInto(fields, body.FirstName, body.LastName)
	var email *string
	if body.Email != nil {
		var ok bool
		if email, ok = cleanEmail(*body.Email); !ok {
			fields["email"] = "Not a valid email address."
		}
	}
	if len(fields) > 0 {
		return errInvalid("Some values are not valid.", fields)
	}
	was := ""
	if q.sess.User.Email != nil {
		was = *q.sess.User.Email
	}
	now := was
	if body.Email != nil {
		now = ""
		if email != nil {
			now = *email
		}
	}
	// A link for a new password goes to this address, so changing it is as much as changing the password.
	if now != was {
		if err := q.requireRecent(); err != nil {
			return err
		}
	}
	var updated user
	if err := s.tx(q.ctx(), func(tx pgx.Tx) error {
		if err := q.stillSignedIn(tx); err != nil {
			return err
		}
		var err error
		updated, err = scanUser(tx.QueryRow(q.ctx(), `UPDATE users AS u SET first_name=COALESCE($2, first_name), last_name=COALESCE($3, last_name),
			display_name=CASE WHEN $2::text IS NULL AND $3::text IS NULL THEN display_name ELSE trim(COALESCE($2, first_name) || ' ' || COALESCE($3, last_name)) END,
			email=CASE WHEN $4 THEN $5 ELSE email END, updated_at=$6 WHERE u.id=$1 RETURNING `+userColumns,
			q.sess.User.ID, body.FirstName, body.LastName, body.Email != nil, email, s.now()))
		if isUnique(err) {
			return errField("email", "Another user has this address.")
		} else if err != nil {
			return err
		}
		if updated.DisplayName != q.sess.User.DisplayName {
			// People at a computer are asked by this name.
			if err := s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "account.name_changed",
				Metadata: map[string]string{"from": q.sess.User.DisplayName, "to": updated.DisplayName}})); err != nil {
				return err
			}
		}
		if now != was {
			// A link that went to the old address is worth nothing now.
			if _, err := tx.Exec(q.ctx(), `DELETE FROM password_resets WHERE user_id=$1`, updated.ID); err != nil {
				return err
			}
			if err := s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "account.email_changed"})); err != nil {
				return err
			}
		}
		return nil
	}); err != nil {
		return err
	}
	return q.json(http.StatusOK, updated)
}

// sentPicture reads the picture of a request: its bytes, or as hexadecimal digits inside JSON. The page sends
// the second. A firewall in front of the server often takes no pictures as they are, and answers itself.
func sentPicture(q *request) ([]byte, error) {
	kind, _, _ := mime.ParseMediaType(q.r.Header.Get("Content-Type"))
	inJSON := kind == "application/json"
	limit := int64(maxPictureBytes)
	if inJSON {
		limit = int64(hex.EncodedLen(maxPictureBytes)) + 100
	}
	raw, err := io.ReadAll(http.MaxBytesReader(q.w, q.r.Body, limit))
	if err != nil {
		var tooLarge *http.MaxBytesError
		if errors.As(err, &tooLarge) {
			return nil, err
		}
		return nil, errInvalid("The picture did not arrive whole.", nil)
	}
	if !inJSON {
		return raw, nil
	}
	var in struct {
		Picture string `json:"picture_hex"`
	}
	dec := json.NewDecoder(bytes.NewReader(raw))
	dec.DisallowUnknownFields()
	if err := dec.Decode(&in); err != nil {
		return nil, errInvalid("The request body is not valid.", nil)
	}
	picture, err := hex.DecodeString(in.Picture)
	if err != nil {
		return nil, errInvalid("The request body is not valid.", nil)
	}
	return picture, nil
}

// setPicture takes a PNG or JPEG and stores what this server drew from it, never the bytes that were sent.
func (s *Server) setPicture(q *request) error {
	raw, err := sentPicture(q)
	if err != nil {
		return err
	}
	notOne := errInvalid("Use a PNG or JPEG picture of at most 512 by 512 pixels.", nil)
	// Its size is looked at before it is unpacked: a small file can hold an enormous picture.
	about, _, err := image.DecodeConfig(bytes.NewReader(raw))
	if err != nil || about.Width < 1 || about.Height < 1 || about.Width > maxPictureSide || about.Height > maxPictureSide {
		return notOne
	}
	picture, _, err := image.Decode(bytes.NewReader(raw))
	if err != nil {
		return notOne
	}
	var drawn bytes.Buffer
	if err := png.Encode(&drawn, picture); err != nil {
		return err
	}
	return s.pictureChanged(q, `INSERT INTO user_pictures (user_id, png, changed_at) VALUES ($1,$2,$3)
		ON CONFLICT (user_id) DO UPDATE SET png=EXCLUDED.png, changed_at=EXCLUDED.changed_at`, drawn.Bytes(), s.now())
}

func (s *Server) deletePicture(q *request) error {
	return s.pictureChanged(q, `DELETE FROM user_pictures WHERE user_id=$1`)
}

func (s *Server) pictureChanged(q *request, sql string, args ...any) error {
	if err := s.tx(q.ctx(), func(tx pgx.Tx) error {
		if err := q.stillSignedIn(tx); err != nil {
			return err
		}
		_, err := tx.Exec(q.ctx(), sql, append([]any{q.sess.User.ID}, args...)...)
		return err
	}); err != nil {
		return err
	}
	return q.noContent()
}

// getPicture shows the picture of anyone on this server to whoever is signed in to it.
func (s *Server) getPicture(q *request) error {
	id, err := q.pathID()
	if err != nil {
		return err
	}
	var data []byte
	err = s.db.QueryRow(q.ctx(), `SELECT p.png FROM user_pictures p JOIN users u ON u.id=p.user_id WHERE u.id=$1 AND u.tenant_id=$2`, id, s.tenantID).Scan(&data)
	if isNoRows(err) {
		return errNotFound
	} else if err != nil {
		return err
	}
	q.w.Header().Set("Content-Type", "image/png")
	// The page asks with the time it was changed in the address, so another picture is another address.
	q.w.Header().Set("Cache-Control", "private, max-age=86400")
	_, err = q.w.Write(data)
	return err
}
