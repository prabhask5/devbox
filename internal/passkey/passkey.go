// Package passkey checks passkeys: that one was made for this devbox, and that somebody holds
// one of those that were (WebAuthn, https://www.w3.org/TR/webauthn-3/). It asks for no proof of
// which maker's device holds it, and always for the person: a face, a finger or a device's code.
package passkey

import (
	"bytes"
	"crypto"
	"crypto/ecdsa"
	"crypto/ed25519"
	"crypto/elliptic"
	"crypto/rsa"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/base64"
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"math/big"
	"slices"
)

// The signatures a passkey may make, by their COSE numbers, the best first.
const (
	es256 = -7
	eddsa = -8
	rs256 = -257
)

// Algorithms are what a new passkey is asked for.
var Algorithms = []int{es256, eddsa, rs256}

// Party is who a passkey is for.
type Party struct {
	// ID is the domain it is bound to: "example.com" opens dev.example.com and code.example.com.
	ID string
	// Origins are the pages that may use it: "https://dev.example.com".
	Origins []string
}

// Key is a passkey as devbox keeps it.
type Key struct {
	ID     []byte // the credential's
	Public []byte // the COSE key
	Count  uint32 // the signature counter, 0 where the maker has none
}

// Bytes is binary in JSON, as browsers write it: base64url.
type Bytes []byte

// UnmarshalJSON reads base64url, with or without its padding.
func (b *Bytes) UnmarshalJSON(data []byte) error {
	var text string
	if err := json.Unmarshal(data, &text); err != nil {
		return err
	}
	raw, err := base64.RawURLEncoding.DecodeString(string(bytes.TrimRight([]byte(text), "=")))
	if err != nil {
		return err
	}
	*b = raw
	return nil
}

// MarshalJSON writes base64url without padding.
func (b Bytes) MarshalJSON() ([]byte, error) {
	return json.Marshal(base64.RawURLEncoding.EncodeToString(b))
}

// Made is what the browser answers after it made a passkey.
type Made struct {
	Client      Bytes `json:"client"`      // clientDataJSON
	Attestation Bytes `json:"attestation"` // attestationObject
}

// Held is what the browser answers when somebody used one.
type Held struct {
	ID        Bytes `json:"id"`
	Client    Bytes `json:"client"`
	Data      Bytes `json:"data"` // authenticatorData
	Signature Bytes `json:"signature"`
}

var (
	errOther    = errors.New("the passkey answered another question")
	errPlace    = errors.New("the passkey was used on another page")
	errPerson   = errors.New("the device did not check who holds it")
	errKind     = errors.New("the passkey signs in a way devbox does not know")
	errUnsigned = errors.New("the passkey's signature is wrong")
	errCopied   = errors.New("the passkey was used before by a copy of it")
)

// Flags of the authenticator data.
const (
	flagPresent  = 1 << 0
	flagVerified = 1 << 2
	flagKey      = 1 << 6
)

func (p Party) client(data []byte, kind string, challenge []byte) error {
	var c struct {
		Type      string `json:"type"`
		Challenge Bytes  `json:"challenge"`
		Origin    string `json:"origin"`
	}
	if err := json.Unmarshal(data, &c); err != nil {
		return fmt.Errorf("the browser's answer is not whole: %w", err)
	}
	if c.Type != kind || subtle.ConstantTimeCompare(c.Challenge, challenge) != 1 || len(challenge) == 0 {
		return errOther
	}
	if !slices.Contains(p.Origins, c.Origin) {
		return errPlace
	}
	return nil
}

// authenticator reads the authenticator data's fixed part.
func (p Party) authenticator(data []byte) (flags byte, count uint32, rest []byte, err error) {
	want := sha256.Sum256([]byte(p.ID))
	if len(data) < 37 {
		return 0, 0, nil, errOther
	}
	if !bytes.Equal(data[:32], want[:]) {
		return 0, 0, nil, errPlace
	}
	flags = data[32]
	if flags&flagPresent == 0 || flags&flagVerified == 0 {
		return 0, 0, nil, errPerson
	}
	return flags, binary.BigEndian.Uint32(data[33:37]), data[37:], nil
}

// Create checks a new passkey against the challenge it was made with.
func (p Party) Create(made Made, challenge []byte) (*Key, error) {
	if err := p.client(made.Client, "webauthn.create", challenge); err != nil {
		return nil, err
	}
	value, _, err := decode(made.Attestation, 0)
	if err != nil {
		return nil, err
	}
	object, _ := value.(map[any]any)
	data, _ := object["authData"].([]byte)
	flags, count, rest, err := p.authenticator(data)
	if err != nil {
		return nil, err
	}
	// The maker's id, the length of the credential's id, that id, its key.
	if flags&flagKey == 0 || len(rest) < 18 {
		return nil, errOther
	}
	n := int(binary.BigEndian.Uint16(rest[16:18]))
	if rest = rest[18:]; n == 0 || n > 1023 || len(rest) < n {
		return nil, errOther
	}
	id, public := rest[:n], rest[n:]
	_, after, err := decode(public, 0)
	if err != nil {
		return nil, err
	}
	key := &Key{ID: bytes.Clone(id), Public: bytes.Clone(public[:len(public)-len(after)]), Count: count}
	if _, err := parse(key.Public); err != nil {
		return nil, err
	}
	return key, nil
}

// Use checks that the holder of key answered challenge, and returns the counter to keep.
func (p Party) Use(held Held, key Key, challenge []byte) (uint32, error) {
	if err := p.client(held.Client, "webauthn.get", challenge); err != nil {
		return 0, err
	}
	_, count, _, err := p.authenticator(held.Data)
	if err != nil {
		return 0, err
	}
	public, err := parse(key.Public)
	if err != nil {
		return 0, err
	}
	hash := sha256.Sum256(held.Client)
	signed := append(bytes.Clone(held.Data), hash[:]...)
	digest := sha256.Sum256(signed)
	good := false
	switch k := public.(type) {
	case *ecdsa.PublicKey:
		good = ecdsa.VerifyASN1(k, digest[:], held.Signature)
	case ed25519.PublicKey:
		good = ed25519.Verify(k, signed, held.Signature)
	case *rsa.PublicKey:
		good = rsa.VerifyPKCS1v15(k, crypto.SHA256, digest[:], held.Signature) == nil
	}
	if !good {
		return 0, errUnsigned
	}
	// Synced passkeys have no counter and always say 0.
	if (count != 0 || key.Count != 0) && count <= key.Count {
		return 0, errCopied
	}
	return count, nil
}

// parse reads a COSE key.
func parse(data []byte) (crypto.PublicKey, error) {
	value, _, err := decode(data, 0)
	if err != nil {
		return nil, err
	}
	m, _ := value.(map[any]any)
	part := func(n int64) []byte { b, _ := m[n].([]byte); return b }
	number := func(n int64) int64 { v, _ := m[n].(int64); return v }
	switch kind, how := number(1), number(3); {
	case kind == 2 && how == es256 && number(-1) == 1:
		x, y := part(-2), part(-3)
		if len(x) != 32 || len(y) != 32 {
			return nil, errKind
		}
		key, err := ecdsa.ParseUncompressedPublicKey(elliptic.P256(), slices.Concat([]byte{4}, x, y))
		if err != nil {
			return nil, errKind
		}
		return key, nil
	case kind == 1 && how == eddsa && number(-1) == 6 && len(part(-2)) == ed25519.PublicKeySize:
		return ed25519.PublicKey(part(-2)), nil
	case kind == 3 && how == rs256:
		n, e := new(big.Int).SetBytes(part(-1)), new(big.Int).SetBytes(part(-2))
		if n.BitLen() < 2048 || n.BitLen() > 8192 || !e.IsInt64() || e.Int64() < 3 || e.Int64() > 1<<31-1 {
			return nil, errKind
		}
		return &rsa.PublicKey{N: n, E: int(e.Int64())}, nil
	}
	return nil, errKind
}
