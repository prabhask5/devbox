package gateway

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"net"
	"strings"
	"time"

	"golang.org/x/crypto/ssh"
)

// Whether the gateway's SSH server would let a key in as a user, asked the way a client asks
// before it signs (RFC 4252 § 7, a public key without a signature): `devbox pair` checks each
// entry it hands to the Rex app with it, and `devbox doctor` each key. Only the public key is
// needed, so it works for a device's key, whose private half never leaves the device. The
// gateway counts such a connection neither as a login nor as a failure.

// ProbeResult is what `devbox-gateway probe-key` prints, one JSON object.
type ProbeResult struct {
	V        int    `json:"v"`
	User     string `json:"user"`
	Accepted bool   `json:"accepted"`
	Error    string `json:"error,omitempty"` // when the gateway could not be asked
}

// errProbed ends the probe once the server has said it would take the key: nothing is signed.
var errProbed = errors.New("the server would take the key; nothing is signed")

// probeSigner offers a public key and refuses to sign with it.
type probeSigner struct {
	key    ssh.PublicKey
	signed *bool
}

func (p probeSigner) PublicKey() ssh.PublicKey { return p.key }

func (p probeSigner) Sign(io.Reader, []byte) (*ssh.Signature, error) {
	*p.signed = true
	return nil, errProbed
}

func (p probeSigner) SignWithAlgorithm(io.Reader, []byte, string) (*ssh.Signature, error) {
	*p.signed = true
	return nil, errProbed
}

// Algorithms are the signature algorithms the gateway accepts for the key's kind.
func (p probeSigner) Algorithms() []string {
	if p.key.Type() == ssh.KeyAlgoRSA {
		return []string{ssh.KeyAlgoRSASHA512, ssh.KeyAlgoRSASHA256}
	}
	return []string{p.key.Type()}
}

// ProbeKey asks the SSH server at address, whose host key must be hostKey, whether it would let
// key log in as user. An error says the server could not be asked.
func ProbeKey(ctx context.Context, address string, hostKey, key ssh.PublicKey, user string, timeout time.Duration) (bool, error) {
	signed := false
	config := &ssh.ClientConfig{
		User:              user,
		Auth:              []ssh.AuthMethod{ssh.PublicKeys(probeSigner{key: key, signed: &signed})},
		Timeout:           timeout,
		HostKeyAlgorithms: []string{hostKey.Type()},
		HostKeyCallback: func(_ string, _ net.Addr, offered ssh.PublicKey) error {
			if !bytes.Equal(offered.Marshal(), hostKey.Marshal()) {
				return errors.New("the gateway answered with another host key")
			}
			return nil
		},
	}
	conn, err := (&net.Dialer{Timeout: timeout}).DialContext(ctx, "tcp", address)
	if err != nil {
		return false, fmt.Errorf("the gateway's SSH server does not answer at %s: %w", address, err)
	}
	defer conn.Close() //nolint:errcheck // a probe's connection
	_ = conn.SetDeadline(time.Now().Add(timeout))
	client, _, _, err := ssh.NewClientConn(conn, address, config)
	if client != nil {
		_ = client.Close()
		return true, nil // it let a key in without a signature: not the gateway, but in
	}
	switch {
	case signed:
		return true, nil
	case err != nil && strings.Contains(err.Error(), "unable to authenticate"):
		return false, nil
	case err != nil:
		return false, fmt.Errorf("the gateway's SSH server could not be asked: %w", err)
	}
	return false, nil
}
