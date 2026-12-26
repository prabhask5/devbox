// Package owner signs in to a gateway as its owner does: with the link that `devbox passkey` prints
// and a passkey, which a stand-in for the system's makes.
package owner

import (
	"context"
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"strings"
	"time"

	"github.com/prabhask5/devbox/internal/gateway"
	"github.com/prabhask5/devbox/tests/fakes/authenticator"
)

// host is DevRex's address in the tests.
const host = "dev.example.com"

// api asks DevRex's API as a page of its own does.
func api(base, method, path string, body any, cookies ...*http.Cookie) (*http.Response, error) {
	data, _ := json.Marshal(body)
	r, err := http.NewRequest(method, base+"/api/v1/"+path, strings.NewReader(string(data)))
	if err != nil {
		return nil, err
	}
	r.Host = host
	r.Header.Set("Origin", "https://"+host)
	r.Header.Set("Content-Type", "application/json")
	r.Header.Set("User-Agent", "Mozilla/5.0 (Macintosh) Version/26.0 Safari/605.1.15")
	for _, c := range cookies {
		r.AddCookie(c)
	}
	return http.DefaultClient.Do(r)
}

// Link writes a one-time link for the gateway, and returns its key once the gateway has it.
func Link(file, base string) (string, error) {
	link := make([]byte, 24)
	_, _ = rand.Read(link)
	text := hex.EncodeToString(link)
	sum := sha256.Sum256([]byte(text))
	data, _ := json.Marshal(gateway.PasskeyLink{V: 1, Hash: hex.EncodeToString(sum[:]), Until: time.Now().Add(10 * time.Minute).UnixMilli()})
	if err := os.WriteFile(file, data, 0o644); err != nil {
		return "", err
	}
	for end := time.Now().Add(5 * time.Second); time.Now().Before(end); time.Sleep(20 * time.Millisecond) {
		answer, err := api(base, http.MethodGet, "auth/link/"+text, nil)
		if err != nil {
			return "", err
		}
		body, _ := io.ReadAll(answer.Body)
		_ = answer.Body.Close()
		if strings.Contains(string(body), `"new"`) {
			return text, nil
		}
	}
	return "", errors.New("the gateway did not take the link")
}

// SignIn makes a passkey and returns the cookie of who is in.
func SignIn(file, base string) (string, error) {
	link, err := Link(file, base)
	if err != nil {
		return "", err
	}
	opened, err := api(base, http.MethodPost, "auth/link/"+link, struct{}{})
	if err != nil {
		return "", err
	}
	_ = opened.Body.Close()
	asked, err := api(base, http.MethodGet, "auth/passkey", nil)
	if err != nil {
		return "", err
	}
	defer asked.Body.Close()
	var ask struct{ Challenge string }
	if err := json.NewDecoder(asked.Body).Decode(&ask); err != nil {
		return "", err
	}
	made := authenticator.New(authenticator.ES256, "example.com", "https://"+host).Create(ask.Challenge)
	made["challenge"] = ask.Challenge
	done, err := api(base, http.MethodPut, "auth/passkey", made, opened.Cookies()...)
	if err != nil {
		return "", err
	}
	_ = done.Body.Close()
	for _, c := range done.Cookies() {
		if c.Name == "devbox_in" {
			return c.Value, nil
		}
	}
	return "", fmt.Errorf("signing in answered %s", done.Status)
}

// Editor hands who is in on to the editor's address, and returns the cookie they have there.
func Editor(base, in string) (string, error) {
	asked, err := api(base, http.MethodPost, "auth/ticket", map[string]string{"next": "/"}, &http.Cookie{Name: "devbox_in", Value: in})
	if err != nil {
		return "", err
	}
	defer asked.Body.Close()
	var ticket struct{ URL string }
	if err := json.NewDecoder(asked.Body).Decode(&ticket); err != nil {
		return "", err
	}
	there, err := url.Parse(ticket.URL)
	if err != nil {
		return "", err
	}
	req, err := http.NewRequestWithContext(context.Background(), http.MethodGet, base+there.Path, http.NoBody)
	if err != nil {
		return "", err
	}
	req.Host = there.Host
	handed, err := http.DefaultTransport.RoundTrip(req)
	if err != nil {
		return "", err
	}
	_ = handed.Body.Close()
	for _, c := range handed.Cookies() {
		if c.Name == "devbox_in" {
			return c.Value, nil
		}
	}
	return "", fmt.Errorf("the ticket answered %s", handed.Status)
}
