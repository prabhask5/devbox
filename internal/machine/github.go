package machine

import (
	"context"
	"crypto"
	"crypto/rsa"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"math/big"
	"net/http"
	"net/url"
	"strings"
	"sync"
	"time"
)

// GitHub signs a word for every run of a workflow that says which run it is: of which repository,
// started how, for whom it is meant. That is how a machine proves itself.

// Issuer is who signs it.
const Issuer = "https://token.actions.githubusercontent.com"

// Word is what a run's word says.
type Word struct {
	Issuer     string `json:"iss"`
	Audience   string `json:"aud"`
	Expires    int64  `json:"exp"`
	NotBefore  int64  `json:"nbf"`
	Repository string `json:"repository"`
	Event      string `json:"event_name"`
	Run        string `json:"run_id"`
	Visibility string `json:"repository_visibility"`
}

// Prove asks GitHub for the word of the run this program is in, for one address.
func Prove(ctx context.Context, web *http.Client, at, key, audience string) (string, error) {
	u, err := url.Parse(at)
	if err != nil || at == "" || key == "" {
		return "", errors.New("this is no run of GitHub's that may prove who it is: its workflow needs the permission id-token: write")
	}
	q := u.Query()
	q.Set("audience", audience)
	u.RawQuery = q.Encode()
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, u.String(), http.NoBody)
	if err != nil {
		return "", err
	}
	req.Header.Set("Authorization", "Bearer "+key)
	var got struct {
		Value string `json:"value"`
	}
	if err := getJSON(web, req, &got); err != nil {
		return "", err
	}
	return got.Value, nil
}

func getJSON(web *http.Client, req *http.Request, into any) error {
	resp, err := web.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close() //nolint:errcheck // read below
	data, err := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if err != nil {
		return err
	}
	if resp.StatusCode != http.StatusOK {
		return fmt.Errorf("%s answered %s", req.URL.Host, resp.Status)
	}
	return json.Unmarshal(data, into)
}

// Judge checks words, with GitHub's own keys.
type Judge struct {
	Web *http.Client
	Now func() time.Time

	mu   sync.Mutex
	keys map[string]*rsa.PublicKey
	read time.Time
}

const (
	keysHold = 6 * time.Hour
	askAgain = 30 * time.Second // for a key that is not known, at the most
	leeway   = time.Minute
)

func (j *Judge) key(ctx context.Context, id string) (*rsa.PublicKey, error) {
	j.mu.Lock()
	defer j.mu.Unlock()
	since := j.Now().Sub(j.read)
	if k := j.keys[id]; k != nil && since < keysHold {
		return k, nil
	}
	if j.keys != nil && since < askAgain {
		return nil, errors.New("GitHub has no such key")
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, Issuer+"/.well-known/jwks", http.NoBody)
	if err != nil {
		return nil, err
	}
	var got struct {
		Keys []struct {
			ID   string `json:"kid"`
			Kind string `json:"kty"`
			N    string `json:"n"`
			E    string `json:"e"`
		} `json:"keys"`
	}
	if err := getJSON(j.Web, req, &got); err != nil {
		return nil, err
	}
	keys := map[string]*rsa.PublicKey{}
	for _, k := range got.Keys {
		n, err1 := base64.RawURLEncoding.DecodeString(k.N)
		e, err2 := base64.RawURLEncoding.DecodeString(k.E)
		if k.Kind != "RSA" || err1 != nil || err2 != nil || len(n) < 256 || len(e) > 4 {
			continue
		}
		keys[k.ID] = &rsa.PublicKey{N: new(big.Int).SetBytes(n), E: int(new(big.Int).SetBytes(e).Int64())}
	}
	j.keys, j.read = keys, j.Now()
	if k := keys[id]; k != nil {
		return k, nil
	}
	return nil, errors.New("GitHub has no such key")
}

// Read says what a word says, when GitHub signed it, it is for this address and it holds now.
func (j *Judge) Read(ctx context.Context, word, audience string) (Word, error) {
	var w Word
	parts := strings.Split(word, ".")
	if len(parts) != 3 {
		return w, errors.New("that is no word of GitHub's")
	}
	raw := make([][]byte, 3)
	for i, p := range parts {
		data, err := base64.RawURLEncoding.DecodeString(p)
		if err != nil {
			return w, errors.New("that is no word of GitHub's")
		}
		raw[i] = data
	}
	var head struct {
		Alg string `json:"alg"`
		ID  string `json:"kid"`
	}
	if json.Unmarshal(raw[0], &head) != nil || head.Alg != "RS256" {
		return w, errors.New("that is no word of GitHub's")
	}
	key, err := j.key(ctx, head.ID)
	if err != nil {
		return w, err
	}
	sum := sha256.Sum256([]byte(parts[0] + "." + parts[1]))
	if rsa.VerifyPKCS1v15(key, crypto.SHA256, sum[:], raw[2]) != nil {
		return w, errors.New("GitHub did not sign that")
	}
	if err := json.Unmarshal(raw[1], &w); err != nil {
		return w, err
	}
	now := j.Now()
	switch {
	case w.Issuer != Issuer:
		return w, errors.New("somebody else signed that")
	case w.Audience != audience:
		return w, errors.New("that is meant for another address")
	case now.After(time.Unix(w.Expires, 0).Add(leeway)), now.Add(leeway).Before(time.Unix(w.NotBefore, 0)):
		return w, errors.New("that does not hold any more")
	}
	return w, nil
}
