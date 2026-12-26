// Package authenticator is a device that makes and holds passkeys, for the tests: what a
// phone's face check does, with a key in memory.
package authenticator

import (
	"crypto"
	"crypto/ecdsa"
	"crypto/ed25519"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/rsa"
	"crypto/sha256"
	"encoding/base64"
	"encoding/binary"
	"encoding/json"
	"math/big"
)

// Device holds one passkey.
type Device struct {
	ID     []byte
	Count  uint32 // goes up with each use; 0 stays 0, as for a synced passkey
	Origin string
	Party  string
	// Unchecked leaves out that the person was checked.
	Unchecked bool

	key  crypto.Signer
	cose []byte
}

// Kinds of key.
const (
	ES256 = "es256"
	EdDSA = "eddsa"
	RS256 = "rs256"
)

// New makes a device with a passkey of kind for party, used on the page origin.
func New(kind, party, origin string) *Device {
	d := &Device{Party: party, Origin: origin, ID: random(20)}
	switch kind {
	case ES256:
		key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
		must(err)
		point, err := key.PublicKey.Bytes()
		must(err)
		d.key = key
		d.cose = cbor(pairs{{1, 2}, {3, -7}, {-1, 1}, {-2, point[1:33]}, {-3, point[33:]}})
	case EdDSA:
		public, key, err := ed25519.GenerateKey(rand.Reader)
		must(err)
		d.key = key
		d.cose = cbor(pairs{{1, 1}, {3, -8}, {-1, 6}, {-2, []byte(public)}})
	default:
		key, err := rsa.GenerateKey(rand.Reader, 2048)
		must(err)
		d.key = key
		d.cose = cbor(pairs{{1, 3}, {3, -257}, {-1, key.N.Bytes()}, {-2, big.NewInt(int64(key.E)).Bytes()}})
	}
	return d
}

// Create answers a request for a new passkey, as the app sends it.
func (d *Device) Create(challenge string) map[string]any {
	id := binary.BigEndian.AppendUint16(make([]byte, 16), uint16(len(d.ID))) //nolint:gosec // 20
	data := append(append(append(d.data(1<<6), id...), d.ID...), d.cose...)
	object := cbor(pairs{{"fmt", "none"}, {"attStmt", pairs{}}, {"authData", data}})
	return map[string]any{"client": encode(d.client("webauthn.create", challenge)), "attestation": encode(object)}
}

// Use answers a request to sign in, as the app sends it.
func (d *Device) Use(challenge string) map[string]any {
	if d.Count > 0 {
		d.Count++
	}
	data, client := d.data(0), d.client("webauthn.get", challenge)
	hash := sha256.Sum256(client)
	signed := append(append([]byte{}, data...), hash[:]...)
	var signature []byte
	var err error
	if key, ok := d.key.(ed25519.PrivateKey); ok {
		signature = ed25519.Sign(key, signed)
	} else {
		digest := sha256.Sum256(signed)
		signature, err = d.key.Sign(rand.Reader, digest[:], crypto.SHA256)
		must(err)
	}
	return map[string]any{"id": encode(d.ID), "client": encode(client), "data": encode(data), "signature": encode(signature)}
}

func (d *Device) client(kind, challenge string) []byte {
	data, err := json.Marshal(map[string]any{"type": kind, "challenge": challenge, "origin": d.Origin, "crossOrigin": false})
	must(err)
	return data
}

func (d *Device) data(more byte) []byte {
	party := sha256.Sum256([]byte(d.Party))
	flags := byte(1|1<<2) | more
	if d.Unchecked {
		flags &^= 1 << 2
	}
	return binary.BigEndian.AppendUint32(append(party[:], flags), d.Count)
}

func encode(b []byte) string { return base64.RawURLEncoding.EncodeToString(b) }

func random(n int) []byte {
	b := make([]byte, n)
	_, _ = rand.Read(b)
	return b
}

func must(err error) {
	if err != nil {
		panic(err)
	}
}

type pairs [][2]any

func cbor(v any) []byte {
	head := func(kind byte, n int) []byte {
		switch {
		case n < 24:
			return []byte{kind<<5 | byte(n)}
		case n < 256:
			return []byte{kind<<5 | 24, byte(n)}
		}
		return binary.BigEndian.AppendUint16([]byte{kind<<5 | 25}, uint16(n)) //nolint:gosec // short
	}
	switch v := v.(type) {
	case int:
		if v < 0 {
			return head(1, -1-v)
		}
		return head(0, v)
	case []byte:
		return append(head(2, len(v)), v...)
	case string:
		return append(head(3, len(v)), v...)
	case pairs:
		out := head(5, len(v))
		for _, p := range v {
			out = append(append(out, cbor(p[0])...), cbor(p[1])...)
		}
		return out
	}
	panic("the test writes no such CBOR")
}
