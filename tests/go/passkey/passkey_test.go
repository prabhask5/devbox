package passkey_test

import (
	"encoding/base64"
	"encoding/json"
	"testing"

	"github.com/prabhask5/devbox/internal/passkey"
	"github.com/prabhask5/devbox/tests/fakes/authenticator"
)

var party = passkey.Party{ID: "example.com", Origins: []string{"https://dev.example.com", "https://code.example.com"}}

func challenge() ([]byte, string) {
	c := []byte("a challenge of thirty-two bytes.")
	return c, base64.RawURLEncoding.EncodeToString(c)
}

func as[T any](t *testing.T, v any) T {
	t.Helper()
	data, err := json.Marshal(v)
	if err != nil {
		t.Fatal(err)
	}
	var out T
	if err := json.Unmarshal(data, &out); err != nil {
		t.Fatal(err)
	}
	return out
}

func TestEveryKindOfPasskeyIsMadeAndUsed(t *testing.T) {
	raw, text := challenge()
	for _, kind := range []string{authenticator.ES256, authenticator.EdDSA, authenticator.RS256} {
		t.Run(kind, func(t *testing.T) {
			device := authenticator.New(kind, "example.com", "https://dev.example.com")
			key, err := party.Create(as[passkey.Made](t, device.Create(text)), raw)
			if err != nil {
				t.Fatal(err)
			}
			if string(key.ID) != string(device.ID) {
				t.Fatalf("kept the id %x, not %x", key.ID, device.ID)
			}
			// The same one opens the editor's address.
			device.Origin = "https://code.example.com"
			if _, err := party.Use(as[passkey.Held](t, device.Use(text)), *key, raw); err != nil {
				t.Fatal(err)
			}
		})
	}
}

func TestWhatIsNotTheOwnersPasskeyIsRefused(t *testing.T) {
	raw, text := challenge()
	other := base64.RawURLEncoding.EncodeToString([]byte("another challenge, not this one."))
	fresh := func() (*authenticator.Device, passkey.Key) {
		device := authenticator.New(authenticator.ES256, "example.com", "https://dev.example.com")
		key, err := party.Create(as[passkey.Made](t, device.Create(text)), raw)
		if err != nil {
			t.Fatal(err)
		}
		return device, *key
	}
	for name, spoil := range map[string]func(*authenticator.Device, *passkey.Key) passkey.Held{
		"another challenge": func(d *authenticator.Device, _ *passkey.Key) passkey.Held { return as[passkey.Held](t, d.Use(other)) },
		"another page": func(d *authenticator.Device, _ *passkey.Key) passkey.Held {
			d.Origin = "https://dev.example.com.evil.net"
			return as[passkey.Held](t, d.Use(text))
		},
		"another domain": func(d *authenticator.Device, _ *passkey.Key) passkey.Held {
			d.Party = "evil.net"
			return as[passkey.Held](t, d.Use(text))
		},
		"nobody checked": func(d *authenticator.Device, _ *passkey.Key) passkey.Held {
			d.Unchecked = true
			return as[passkey.Held](t, d.Use(text))
		},
		"another key": func(d *authenticator.Device, key *passkey.Key) passkey.Held {
			_, theirs := fresh()
			key.Public = theirs.Public
			return as[passkey.Held](t, d.Use(text))
		},
		"a changed signature": func(d *authenticator.Device, _ *passkey.Key) passkey.Held {
			held := as[passkey.Held](t, d.Use(text))
			held.Data[36]++
			return held
		},
		"a new passkey's answer": func(d *authenticator.Device, _ *passkey.Key) passkey.Held {
			held := as[passkey.Held](t, d.Use(text))
			held.Client = as[passkey.Made](t, d.Create(text)).Client
			return held
		},
		"a copy's older count": func(d *authenticator.Device, key *passkey.Key) passkey.Held {
			d.Count, key.Count = 4, 9
			return as[passkey.Held](t, d.Use(text))
		},
	} {
		t.Run(name, func(t *testing.T) {
			device, key := fresh()
			if _, err := party.Use(spoil(device, &key), key, raw); err == nil {
				t.Fatal("it was let in")
			}
		})
	}
}

func TestACounterIsKept(t *testing.T) {
	raw, text := challenge()
	device := authenticator.New(authenticator.ES256, "example.com", "https://dev.example.com")
	device.Count = 7
	key, err := party.Create(as[passkey.Made](t, device.Create(text)), raw)
	if err != nil {
		t.Fatal(err)
	}
	count, err := party.Use(as[passkey.Held](t, device.Use(text)), *key, raw)
	if err != nil || count != 8 {
		t.Fatalf("count %d, %v", count, err)
	}
}

func FuzzCreate(f *testing.F) {
	raw, text := challenge()
	device := authenticator.New(authenticator.ES256, "example.com", "https://dev.example.com")
	made := device.Create(text)
	object, _ := base64.RawURLEncoding.DecodeString(made["attestation"].(string))
	client, _ := base64.RawURLEncoding.DecodeString(made["client"].(string))
	f.Add(object)
	f.Fuzz(func(_ *testing.T, data []byte) {
		_, _ = party.Create(passkey.Made{Client: client, Attestation: data}, raw)
	})
}
