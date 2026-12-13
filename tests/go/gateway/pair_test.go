package gateway_test

import (
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/rsa"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"golang.org/x/crypto/ssh"

	"github.com/prabhask5/devbox/internal/gateway"
	"github.com/prabhask5/devbox/tests/go/repo"
)

// The token whose SHA-256 is in tests/fixtures/contracts/pair.request.json, and the key of
// pair.received.json: the ed25519 key made from the seed 1, 2, …, 32.
const (
	pairToken = "FAKEpairFAKEpairFAKEpairFAKEpair0123456789abcdef"
	pairedKey = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHm1Vi6P5lT5QHixEuipi6eQH4U65pW+1+DjkQutBJZk"
)

func authorizedLine(t testing.TB, public any) string {
	t.Helper()
	key, err := ssh.NewPublicKey(public)
	if err != nil {
		t.Fatal(err)
	}
	return strings.TrimSpace(string(ssh.MarshalAuthorizedKey(key)))
}

// goldenPage compares a page with tests/fixtures/pair/<name>, or writes it with UPDATE_GOLDEN=1.
func goldenPage(t testing.TB, name, got string) {
	t.Helper()
	path := filepath.Join(repo.Root(t), "tests/fixtures/pair", name)
	if os.Getenv("UPDATE_GOLDEN") == "1" {
		if err := os.WriteFile(path, []byte(got), 0o644); err != nil {
			t.Fatal(err)
		}
		return
	}
	want, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	if got != string(want) {
		t.Errorf("%s differs:\n got %s\nwant %s", name, got, want)
	}
}

func TestPairFilesMatchTheirContracts(t *testing.T) {
	matchesContract[gateway.PairRequest](t, readContract(t, "pair.request.json"))
	matchesContract[gateway.PairReceived](t, readContract(t, "pair.received.json"))
	matchesContract[gateway.SSHHostFile](t, readContract(t, "ssh-host.json"))
	matchesContract[gateway.SSHHostFile](t, readContract(t, "ssh-host.embedded.json"))
	matchesContract[gateway.SSHUnbanFile](t, readContract(t, "ssh-unban.json"))
	for _, name := range []string{"probe.accepted.json", "probe.refused.json", "probe.unreachable.json"} {
		matchesContract[gateway.ProbeResult](t, readContract(t, name))
	}
}

func TestPairingLetsOnePhoneHandItsKeyOnce(t *testing.T) {
	h := start(t, stoppedVM(true), withFakeClock())
	link := "/__devbox/pair/" + pairToken
	// Each step from a fresh minute, so that the attempts of one do not count against the next.
	minute := func() { h.clock.Advance(time.Minute) }
	received := filepath.Join(h.stateDir, "pair-received.json")

	// No pairing: the same answer as a wrong link.
	invalid := h.get(codeHost, link, page)
	if invalid.code != http.StatusNotFound {
		t.Fatalf("without a pairing: %d", invalid.code)
	}
	goldenPage(t, "invalid.html", invalid.body)

	// `devbox pair` wrote pair.json; the clock is where the fixture's expiry is ten
	// minutes ahead.
	request := readContract(t, "pair.request.json")
	h.writeFile(filepath.Join(h.configDir, "pair.json"), request, 0o644)
	opened := h.get(codeHost, link, page)
	if opened.code != http.StatusOK {
		t.Fatalf("the page: %d %s", opened.code, opened.body)
	}
	goldenPage(t, "page.html", opened.body)
	for name, want := range map[string]string{
		"Cache-Control": "no-store", "Referrer-Policy": "same-origin", "X-Frame-Options": "DENY",
		"Content-Type": "text/html; charset=utf-8",
	} {
		if got := opened.header.Get(name); got != want {
			t.Errorf("%s: %q, want %q", name, got, want)
		}
	}
	for _, wrong := range []string{"/__devbox/pair/" + strings.ToUpper(pairToken), "/__devbox/pair/", "/__devbox/pair/short"} {
		if resp := h.get(codeHost, wrong, page); resp.code != http.StatusNotFound || resp.body != invalid.body {
			t.Errorf("%s: %d", wrong, resp.code)
		}
	}

	// What is not a key the SSH server accepts is refused, and the link stays usable.
	minute()
	short, _ := rsa.GenerateKey(rand.Reader, 2048)
	for what, sent := range map[string]string{
		"a fingerprint":      "SHA256:eVkCKHnc5RjanBduU2vmOecbFl3M9wOgHdk24INJytY",
		"an RSA-2048 key":    authorizedLine(t, &short.PublicKey),
		"a key with options": `command="true" ` + pairedKey,
		"two keys":           pairedKey + "\n" + pairedKey,
	} {
		resp := h.do(http.MethodPost, codeHost, link, `{"key": `+quote(sent)+`}`, jsonBody)
		if resp.code != http.StatusBadRequest || !strings.Contains(resp.body, `"error"`) {
			t.Errorf("%s: %d %s", what, resp.code, resp.body)
		}
	}
	if _, err := os.Stat(received); !os.IsNotExist(err) {
		t.Fatalf("a refused key was kept: %v", err)
	}

	// A form sent from another site is refused.
	minute()
	if resp := h.do(http.MethodPost, codeHost, link, "key="+pairedKey, header("Content-Type", "application/x-www-form-urlencoded"), header("Origin", "https://evil.example.com"), page); resp.code != http.StatusForbidden {
		t.Errorf("from another site: %d", resp.code)
	}

	// The phone's form: the key is kept for the CLI, with its comment dropped.
	done := h.do(http.MethodPost, codeHost, link, "key="+strings.ReplaceAll(pairedKey, "+", "%2B")+"+my%20phone", header("Content-Type", "application/x-www-form-urlencoded"), header("Origin", "https://"+codeHost), page)
	if done.code != http.StatusOK {
		t.Fatalf("the key: %d %s", done.code, done.body)
	}
	goldenPage(t, "done.html", done.body)
	kept, err := os.ReadFile(received)
	if err != nil {
		t.Fatal(err)
	}
	if want := readContract(t, "pair.received.json"); strings.TrimSpace(string(kept)) != strings.TrimSpace(strings.Replace(want, "1772600767000", "1772600887000", 1)) {
		t.Errorf("pair-received.json:\n%s\nwant (at two minutes on)\n%s", kept, want)
	}
	if info, _ := os.Stat(received); info.Mode().Perm() != 0o600 {
		t.Errorf("pair-received.json is %o", info.Mode().Perm())
	}

	// Once: the link is spent, for a page and for another key.
	minute()
	if resp := h.get(codeHost, link, page); resp.code != http.StatusNotFound {
		t.Errorf("a spent link: %d", resp.code)
	}
	ecdsaKey, _ := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if resp := h.do(http.MethodPost, codeHost, link, `{"key": "`+authorizedLine(t, &ecdsaKey.PublicKey)+`"}`, jsonBody); resp.code != http.StatusNotFound {
		t.Errorf("a second key: %d %s", resp.code, resp.body)
	}
	if again, _ := os.ReadFile(received); string(again) != string(kept) {
		t.Error("a spent link replaced the key")
	}

	// The audit lines say who and what, and never the token.
	logs := h.logs.String()
	for _, want := range []string{"pair: page opened", "pair: refused a link that is not valid", "pair: refused what was sent", "pair: key received", "SHA256:eVkCKHnc5RjanBduU2vmOecbFl3M9wOgHdk24INJytY", "name=phone"} {
		if !strings.Contains(logs, want) {
			t.Errorf("the log does not say %q", want)
		}
	}
	if strings.Contains(logs, pairToken) || strings.Contains(logs, "pairFAKE") {
		t.Error("the log holds the pairing token")
	}
}

func TestAPairingLinkExpiresAndIsRateLimited(t *testing.T) {
	h := start(t, stoppedVM(true), withFakeClock())
	link := "/__devbox/pair/" + pairToken
	h.writeFile(filepath.Join(h.configDir, "pair.json"), readContract(t, "pair.request.json"), 0o644)

	// Six tries a minute from one address; the seventh waits, even with the right link.
	for i := range 6 {
		if resp := h.get(codeHost, "/__devbox/pair/FAKEguessFAKEguessFAKEguessFAKEguess", page); resp.code != http.StatusNotFound {
			t.Fatalf("guess %d: %d", i+1, resp.code)
		}
	}
	if resp := h.get(codeHost, link, page); resp.code != http.StatusTooManyRequests {
		t.Fatalf("the seventh: %d", resp.code)
	}
	if resp := h.get(codeHost, link, page, header("X-Forwarded-For", "198.51.100.9")); resp.code != http.StatusOK {
		t.Fatalf("another address: %d", resp.code)
	}

	// Ten minutes after it was made, the link is no more.
	h.clock.Advance(10 * time.Minute)
	if resp := h.do(http.MethodPost, codeHost, link, `{"key": "`+pairedKey+`"}`, jsonBody); resp.code != http.StatusNotFound || resp.body != "{\"error\":\"This pairing link is not valid: it is wrong, it was used, or it expired. Run devbox pair on the server for a new one.\"}\n" {
		t.Errorf("an expired link: %d %s", resp.code, resp.body)
	}
	if !strings.Contains(h.logs.String(), "pair: too many attempts") {
		t.Error("the log does not say it limited the attempts")
	}
}

func quote(s string) string {
	return `"` + strings.NewReplacer(`\`, `\\`, `"`, `\"`, "\n", `\n`).Replace(s) + `"`
}
