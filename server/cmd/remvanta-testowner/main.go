// remvanta-testowner plays the owner of a fresh test server from the command line, so that
// end-to-end tests of the apps need no browser. It is a development tool and is not part
// of the image.
//
//	remvanta-testowner -state FILE -server URL -password P setup      signs in, sets up two-step sign-in
//	remvanta-testowner -state FILE -password P login                  signs in again, with the two-step secret from setup
//	remvanta-testowner -state FILE code                               prints a new enrollment code
//	remvanta-testowner -state FILE accept|reject [NAME]               answers a computer that asks to be added
//	remvanta-testowner -state FILE allow view control                 sets what the default policy allows
//	remvanta-testowner -state FILE approve 'URL'                      allows an app's sign-in request
//	remvanta-testowner -state FILE revoke DEVICE_ID                   revokes a device
//
// The state file holds the owner's session and two-step secret for that test server. Keep
// it in a temporary folder and delete it with the server.
package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"time"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/secure"
)

type state struct {
	Server   string `json:"server"`
	Cookie   string `json:"cookie"`
	CSRF     string `json:"csrf"`
	Secret   string `json:"secret"`
	LastStep int64  `json:"last_step"`
}

var st state

// ifMatch is sent as the If-Match header when set.
var ifMatch string

func call(method, path string, body any) (int, map[string]any, error) {
	var payload io.Reader
	if body != nil {
		raw, _ := json.Marshal(body)
		payload = bytes.NewReader(raw)
	}
	req, err := http.NewRequest(method, st.Server+"/api/v1"+path, payload)
	if err != nil {
		return 0, nil, err
	}
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	req.Header.Set("Origin", st.Server)
	if st.Cookie != "" {
		req.AddCookie(&http.Cookie{Name: "rv_session", Value: st.Cookie})
	}
	if st.CSRF != "" {
		req.Header.Set("X-CSRF-Token", st.CSRF)
	}
	if ifMatch != "" {
		req.Header.Set("If-Match", ifMatch)
	}
	res, err := http.DefaultClient.Do(req)
	if err != nil {
		return 0, nil, err
	}
	defer res.Body.Close()
	for _, c := range res.Cookies() {
		if c.Name == "rv_session" && c.Value != "" {
			st.Cookie = c.Value
		}
	}
	out := map[string]any{}
	raw, _ := io.ReadAll(res.Body)
	_ = json.Unmarshal(raw, &out)
	if token, ok := out["csrf_token"].(string); ok {
		st.CSRF = token
	}
	return res.StatusCode, out, nil
}

func must(method, path string, body any, want int) map[string]any {
	status, out, err := call(method, path, body)
	if err != nil {
		fail(err)
	}
	if status != want {
		fail(fmt.Errorf("%s %s: status %d, want %d: %v", method, path, status, want, out["error"]))
	}
	return out
}

// freshCode waits for a two-step code the server has not seen yet: each code works once.
func freshCode() string {
	for time.Now().Unix()/30 <= st.LastStep {
		time.Sleep(time.Second)
	}
	st.LastStep = time.Now().Unix() / 30
	code, err := secure.TOTPCode(st.Secret, time.Now())
	if err != nil {
		fail(err)
	}
	return code
}

// recent repeats a call after proving the owner's identity again, when the server asks.
func recent(method, path string, body any, want int) map[string]any {
	status, out, err := call(method, path, body)
	if err != nil {
		fail(err)
	}
	if status == http.StatusForbidden {
		must("POST", "/auth/step-up", map[string]any{"code": freshCode()}, 200)
		return must(method, path, body, want)
	}
	if status != want {
		fail(fmt.Errorf("%s %s: status %d, want %d: %v", method, path, status, want, out["error"]))
	}
	return out
}

func fail(err error) {
	fmt.Fprintln(os.Stderr, "remvanta-testowner:", err)
	os.Exit(1)
}

// answerJoin accepts or rejects the computer of this name that asks to be added, and prints the
// code it is shown with.
func answerJoin(answer, name string) {
	want := map[string]int{"accept": 201, "reject": 204}[answer]
	for range 60 {
		for _, item := range must("GET", "/join-requests", nil, 200)["items"].([]any) {
			if asks := item.(map[string]any); name == "" || asks["name"] == name {
				recent("POST", "/join-requests/"+asks["id"].(string)+"/"+answer, map[string]any{"code": asks["code"]}, want)
				fmt.Println(asks["code"])
				return
			}
		}
		time.Sleep(500 * time.Millisecond)
	}
	fail(errors.New("no computer of that name asks"))
}

func main() {
	file := flag.String("state", "", "file for the owner's test session (required)")
	server := flag.String("server", "", "server address, for setup")
	password := flag.String("password", "", "the bootstrap owner's password, for setup")
	username := flag.String("username", "admin", "the bootstrap owner's name, for setup")
	flag.Parse()
	if *file == "" || flag.NArg() == 0 {
		fail(errors.New("usage: remvanta-testowner -state FILE [setup|login|code|accept NAME|reject NAME|allow CAPABILITY...|unattended on|off|audit EVENT|approve URL|revoke DEVICE_ID]"))
	}
	if raw, err := os.ReadFile(*file); err == nil {
		_ = json.Unmarshal(raw, &st)
	}
	switch flag.Arg(0) {
	case "setup":
		st = state{Server: *server}
		must("POST", "/auth/login", map[string]any{"identifier": *username, "password": *password}, 200)
		st.Secret = must("POST", "/account/totp/setup", nil, 200)["secret"].(string)
		must("POST", "/account/totp/confirm", map[string]any{"code": freshCode()}, 200)
	case "login":
		st.Cookie, st.CSRF = "", ""
		if status := must("POST", "/auth/login", map[string]any{"identifier": *username, "password": *password}, 200)["status"]; status != "mfa_required" {
			fail(fmt.Errorf("signing in again: %v, not the question for the two-step code", status))
		}
		must("POST", "/auth/mfa", map[string]any{"code": freshCode()}, 200)
	case "code":
		groups := must("GET", "/groups", nil, 200)["items"].([]any)
		code := recent("POST", "/enrollments", map[string]any{"group_id": groups[0].(map[string]any)["id"]}, 201)["code"]
		fmt.Println(code)
	case "line":
		// The whole line the console shows for adding a computer, with the address the
		// server gives for itself.
		groups := must("GET", "/groups", nil, 200)["items"].([]any)
		fmt.Println(recent("POST", "/enrollments", map[string]any{"group_id": groups[0].(map[string]any)["id"]}, 201)["join_line"])
	case "accept", "reject":
		answerJoin(flag.Arg(0), flag.Arg(1))
	case "allow":
		// Lets the default policy offer more than viewing, as an owner would in the console.
		policy := must("GET", "/policies", nil, 200)["items"].([]any)[0].(map[string]any)
		ifMatch = fmt.Sprint(policy["revision"])
		recent("PATCH", "/policies/"+policy["id"].(string), map[string]any{"name": policy["name"], "allowed_capabilities": flag.Args()[1:],
			"unattended_allowed": policy["unattended_allowed"], "browser_unattended_allowed": false,
			"max_session_seconds": policy["max_session_seconds"], "approval_timeout_seconds": policy["approval_timeout_seconds"]}, 200)
		ifMatch = ""
	case "unattended":
		// Lets the default policy allow sessions that nobody at the host answers, or not.
		policy := must("GET", "/policies", nil, 200)["items"].([]any)[0].(map[string]any)
		ifMatch = fmt.Sprint(policy["revision"])
		recent("PATCH", "/policies/"+policy["id"].(string), map[string]any{"name": policy["name"], "allowed_capabilities": policy["allowed_capabilities"],
			"unattended_allowed": flag.Arg(1) == "on", "browser_unattended_allowed": false,
			"max_session_seconds": policy["max_session_seconds"], "approval_timeout_seconds": policy["approval_timeout_seconds"]}, 200)
		ifMatch = ""
	case "audit":
		// Prints "direction bytes" for each audit line of this event that has them.
		for _, item := range must("GET", "/audit?event="+url.QueryEscape(flag.Arg(1)), nil, 200)["items"].([]any) {
			meta, _ := item.(map[string]any)["metadata"].(map[string]any)
			fmt.Println(meta["direction"], meta["bytes"])
		}
	case "devices":
		// Prints "name|app or pc" for each device, one a line. Also the entries the list leaves out.
		for _, item := range must("GET", "/devices?app_only=true", nil, 200)["items"].([]any) {
			device := item.(map[string]any)
			kind := "pc"
			if device["app_only"] == true {
				kind = "app"
			}
			fmt.Printf("%v|%s\n", device["name"], kind)
		}
	case "lastend":
		// Prints "end_reason end_detail" of the newest session ("-" when there is no detail).
		items := must("GET", "/sessions?limit=1", nil, 200)["items"].([]any)
		if len(items) == 0 {
			fail(errors.New("there is no session"))
		}
		last := items[0].(map[string]any)
		detail, _ := last["end_detail"].(string)
		if detail == "" {
			detail = "-"
		}
		fmt.Println(last["end_reason"], detail)
	case "approve":
		asked, err := url.Parse(flag.Arg(1))
		if err != nil || asked.Path != "/authorize" {
			fail(errors.New("approve needs the address the app asked to open"))
		}
		q := asked.Query()
		body := map[string]any{}
		for _, k := range []string{"client_id", "redirect_uri", "code_challenge", "code_challenge_method", "state", "app_name"} {
			body[k] = q.Get(k)
		}
		to := recent("POST", "/apps/authorize", body, 200)["redirect_to"].(string)
		// The browser would now go to the app's loopback address with the code.
		res, err := http.Get(to)
		if err != nil {
			fail(err)
		}
		res.Body.Close()
		if res.StatusCode != 200 {
			fail(fmt.Errorf("the app refused the code: %s", res.Status))
		}
	case "call":
		// One call of the API as the owner: METHOD PATH [JSON]. Prints the answer.
		var body any
		if flag.NArg() > 3 {
			if err := json.Unmarshal([]byte(flag.Arg(3)), &body); err != nil {
				fail(err)
			}
		}
		status, out, err := call(flag.Arg(1), flag.Arg(2), body)
		if err == nil && status == http.StatusForbidden {
			must("POST", "/auth/step-up", map[string]any{"code": freshCode()}, 200)
			status, out, err = call(flag.Arg(1), flag.Arg(2), body)
		}
		if err != nil {
			fail(err)
		}
		raw, _ := json.Marshal(out)
		fmt.Println(string(raw))
		if status >= 400 {
			fail(fmt.Errorf("status %d", status))
		}
	case "revoke":
		recent("DELETE", "/devices/"+flag.Arg(1), nil, 204)
	default:
		fail(errors.New("unknown action"))
	}
	raw, _ := json.Marshal(st)
	if err := os.WriteFile(*file, raw, 0o600); err != nil {
		fail(err)
	}
}
