package gateway

import (
	"cmp"
	"strings"

	"golang.org/x/crypto/ssh"

	"github.com/prabhask5/devbox/internal/api"
)

// The computers that may `ssh devbox`: those of authorized_keys, which only root writes, and those
// that DevRex's settings let in (internal/api/computers.go), which also has the last word about
// the first.

// lets reports whether a computer's key may log in to the VM.
func (s *sshServer) lets(fingerprint string) bool {
	if a := s.g.apiNow(); a != nil {
		if c, known := a.Computer(fingerprint); known {
			return !c.Out
		}
	}
	return s.keys.allowedFingerprint(fingerprint)
}

// nameOf is what a computer is called.
func (s *sshServer) nameOf(fingerprint string) string {
	if a := s.g.apiNow(); a != nil {
		if c, known := a.Computer(fingerprint); known {
			return c.Name
		}
	}
	return s.keys.name(fingerprint)
}

// apiNow is DevRex's API, nil until it is there.
func (g *Gateway) apiNow() *api.API {
	select {
	case <-g.apiReady:
		return g.api
	default:
		return nil
	}
}

// macPort is where the VM finds the Mac that a bridge offers (crates/devbox-core/vm/mac/bridge).
const macPort = 2299

// macAbout is the variable in which the bridge says what the Mac has.
const macAbout = "DEVBOX_MAC"

// offersMac says whether a request asks for the port the VM looks for a Mac at.
func offersMac(request *ssh.Request) bool {
	if request.Type != "tcpip-forward" {
		return false
	}
	var asked struct {
		Address string
		Port    uint32
	}
	return ssh.Unmarshal(request.Payload, &asked) == nil && asked.Port == macPort
}

// mayOfferMac says whether the user lets agents use this Mac. One that was connected before
// DevRex was there is not known to it, and stays as it was.
func (s *sshSession) mayOfferMac() bool {
	a := s.g.apiNow()
	if a == nil {
		return true
	}
	c, known := a.Computer(s.fingerprint)
	return !known || c.Agents
}

func (s *sshSession) isMac(is bool, about string) {
	s.mu.Lock()
	changed := s.mac != is && is || about != "" && about != s.about
	s.mac, s.about = s.mac || is, cmp.Or(about, s.about)
	s.mu.Unlock()
	if a := s.g.apiNow(); changed && a != nil {
		a.Say("computer", nil)
	}
}

// macChannel hears what the bridge says of its Mac, and passes everything on as it is.
type macChannel struct {
	ssh.NewChannel
	s *sshSession
}

func (c macChannel) Accept() (ssh.Channel, <-chan *ssh.Request, error) {
	channel, requests, err := c.NewChannel.Accept()
	if err != nil || c.ChannelType() != "session" {
		return channel, requests, err
	}
	out := make(chan *ssh.Request)
	go func() {
		defer close(out)
		for request := range requests {
			if request.Type == "env" {
				var is struct{ Name, Value string }
				if ssh.Unmarshal(request.Payload, &is) == nil && is.Name == macAbout {
					c.s.isMac(false, printable(is.Value))
				}
			}
			select {
			case out <- request:
			case <-c.s.gone:
				if request.WantReply {
					_ = request.Reply(false, nil)
				}
			}
		}
	}()
	return channel, out, nil
}

func printable(s string) string {
	s = strings.Map(func(r rune) rune {
		if r < ' ' || r == 0x7f {
			return -1
		}
		return r
	}, s)
	return s[:min(len(s), 80)]
}

// The SSH server as DevRex's API sees it.
type computers Gateway

func (c *computers) Way() (user, host, key string, ok bool) {
	g := (*Gateway)(c)
	server, settings := g.sshd.Load(), g.settings()
	if server == nil || settings == nil {
		return "", "", "", false
	}
	host = server.trust.hostName()
	key = strings.TrimSpace(string(ssh.MarshalAuthorizedKey(server.keys.host.PublicKey())))
	return settings.host.User, host, key, host != ""
}

func (c *computers) Keys() []api.Computer {
	server := (*Gateway)(c).sshd.Load()
	if server == nil {
		return nil
	}
	server.keys.keyList.mu.Lock()
	defer server.keys.keyList.mu.Unlock()
	all := make([]api.Computer, 0, len(server.keys.allowedBy))
	for fingerprint, name := range server.keys.allowedBy {
		all = append(all, api.Computer{Fingerprint: fingerprint, Name: cmp.Or(name, "A computer"), Agents: true})
	}
	return all
}

func (c *computers) Used(fingerprint string) int64 {
	server := (*Gateway)(c).sshd.Load()
	if server == nil {
		return 0
	}
	server.keys.mu.Lock()
	defer server.keys.mu.Unlock()
	return server.keys.used[fingerprint]
}

func (c *computers) Recheck() {
	server := (*Gateway)(c).sshd.Load()
	if server == nil {
		return
	}
	server.mu.Lock()
	var over []*sshSession
	for session, fingerprint := range server.sessions {
		session.mu.Lock()
		mac := session.mac
		session.mu.Unlock()
		if !server.lets(fingerprint) || mac && !session.mayOfferMac() {
			over = append(over, session)
		}
	}
	server.mu.Unlock()
	for _, session := range over {
		server.g.log.Info("closing an SSH session that is not let in any more", "key", session.fingerprint)
		session.close()
	}
}

func (c *computers) Mac() (fingerprint, about string) {
	server := (*Gateway)(c).sshd.Load()
	if server == nil {
		return "", ""
	}
	server.mu.Lock()
	defer server.mu.Unlock()
	for session, key := range server.sessions {
		session.mu.Lock()
		mac, says := session.mac, session.about
		session.mu.Unlock()
		if mac {
			return key, says
		}
	}
	return "", ""
}
