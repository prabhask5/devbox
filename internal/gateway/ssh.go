package gateway

import (
	"bytes"
	"context"
	"encoding/binary"
	"errors"
	"fmt"
	"io"
	"net"
	"path/filepath"
	"sort"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"golang.org/x/crypto/ssh"
)

// The gateway's SSH server. It answers SSH itself on the TCP listener and on the
// WebSocket of the SSH host: a connection is authenticated here, with a key the user paired,
// and only then may it wake the VM. The session is relayed over a second SSH connection, from
// the gateway to the VM, channel by channel and request by request, so that everything SSH
// can do works without the gateway knowing it.

var (
	errHostKeyChanged = errors.New("the VM's SSH host key changed")
	errNoHostKey      = errors.New("the devbox's SSH host key is not recorded")
)

// sshServer is the SSH side of a gateway.
type sshServer struct {
	g    *Gateway
	keys *sshKeys

	guard *sshGuard // what is allowed before a connection has logged in
	trust sshTrust  // the SSH host's name, the house's addresses, the unbans asked for
	// When a connection last came from the internet (a public address, not the house's): the
	// proof that the router's forwarding works, which no rule on the router is. Unix ms.
	outsideAt atomic.Int64

	mu       sync.Mutex
	sessions map[*sshSession]string // open sessions and the key each came in with
	hosts    map[*hostSession]bool  // open sessions of the host's shell
	loggedIn int                    // connections that logged in and have not ended: at most sshSessionsMax
	health   struct {
		rejectedAt     time.Time // the VM last refused the gateway's key
		hostKeyChanged bool
	}
	notified map[string]time.Time // addresses whose ban was pushed to the user, and when
	unsigned map[string]Unsigned  // the last time each key was accepted and never signed with, by fingerprint
}

const sshRedraw = 100 * time.Millisecond // between frames of the wake on a terminal

func newSSHServer(g *Gateway) (*sshServer, error) {
	keys, err := loadSSHKeys(filepath.Join(g.opt.StateDir, "ssh"), filepath.Join(g.opt.ConfigDir, sshAuthorizedFile), filepath.Join(g.opt.ConfigDir, hostAuthorizedFile))
	if err != nil {
		return nil, err
	}
	server := &sshServer{g: g, keys: keys, guard: newSSHGuard(), sessions: map[*sshSession]string{}, hosts: map[*hostSession]bool{}, notified: map[string]time.Time{}, unsigned: loadUnsigned(keys.dir)}
	server.reloadKeys()
	return server, nil
}

// reloadKeys reads authorized_keys and host_authorized_keys again when they changed, and ends
// the sessions of keys that are no longer in them.
func (s *sshServer) reloadKeys() {
	s.reloadHostKeys()
	warnings, changed := s.keys.reload()
	for _, warning := range warnings {
		s.g.log.Warn(warning)
	}
	if !changed {
		return
	}
	s.mu.Lock()
	var revoked []*sshSession
	for session, fingerprint := range s.sessions {
		if !s.lets(fingerprint) {
			revoked = append(revoked, session)
		}
	}
	s.mu.Unlock()
	for _, session := range revoked {
		s.g.log.Info("closing an SSH session whose key was removed", "key", session.fingerprint)
		session.close()
	}
}

// loginAttempt is what one connection tried before it logged in, or did not.
type loginAttempt struct {
	asking   bool   // it asked to log in at all (OpenSSH first asks which ways there are)
	offered  bool   // a key
	asked    string // "a password" or "a keyboard-interactive login", asked for instead of a key
	accepted bool   // a key that may log in, which the client then did not prove it holds
	key      string // the fingerprint of the last key accepted, and whether it was the host shell's
	toHost   bool
	refusal  string // why the first key was refused, as the log says it; the client is told it once
}

// Unsigned is a key the gateway accepted from a device that then never signed with it: its SSH
// agent offered the public half without the private one, as macOS's agent does after a restart
// until the key is loaded again.
type Unsigned struct {
	Name        string `json:"name"` // the device it was paired under
	Fingerprint string `json:"fingerprint"`
	From        string `json:"from"`
	At          int64  `json:"at"` // Unix ms
}

// config is the server's side of one connection, conn. tried records what the connection
// offered to log in with: only a connection that asks for a password, or offers nothing at all,
// can be guessing.
func (s *sshServer) config(conn net.Conn, tried *loginAttempt) *ssh.ServerConfig {
	config := &ssh.ServerConfig{
		MaxAuthTries:  6,
		ServerVersion: "SSH-2.0-devbox", // says nothing of the VM, its system or versions
		// Called for every attempt to log in, which only comes once the key exchange is
		// done: from then on, each attempt has its own while.
		AuthLogCallback: func(_ ssh.ConnMetadata, method string, _ error) {
			_ = conn.SetDeadline(time.Now().Add(s.g.t.SSHAuthIdle))
			tried.asking = true
			switch method {
			case "publickey":
				tried.offered = true
			case "password":
				tried.asked = "a password"
			case "keyboard-interactive":
				tried.asked = "a keyboard-interactive login"
			}
		},
		// tried records what was offered, for the ban only: which key logs in is decided by the
		// Permissions returned for it, never by what an earlier key set.
		PublicKeyCallback: func(meta ssh.ConnMetadata, key ssh.PublicKey) (*ssh.Permissions, error) { //nolint:gosec // G408: see above
			permissions, err := s.publicKey(meta.User(), key)
			if err == nil {
				tried.accepted = true
				tried.key, tried.toHost = permissions.Extensions["fingerprint"], permissions.Extensions["to"] == "host"
				return permissions, nil
			}
			if tried.refusal != "" {
				return nil, err
			}
			// The first key refused tells the client why, once: OpenSSH shows it, and so does
			// the Rex app when it shows banners. Clients offer every key they have, so a later
			// key may still log in.
			tried.refusal = err.Error()
			return nil, &ssh.BannerError{Err: err, Message: s.refusedBanner(meta.User(), err.Error())}
		},
	}
	// Signatures with SHA-2 only: no ssh-rsa (SHA-1), no DSA.
	config.PublicKeyAuthAlgorithms = []string{
		ssh.KeyAlgoED25519, ssh.KeyAlgoECDSA256, ssh.KeyAlgoECDSA384, ssh.KeyAlgoECDSA521, ssh.KeyAlgoRSASHA512, ssh.KeyAlgoRSASHA256,
	}
	config.KeyExchanges = []string{ssh.KeyExchangeMLKEM768X25519, ssh.KeyExchangeCurve25519}
	config.Ciphers = []string{ssh.CipherChaCha20Poly1305, ssh.CipherAES256GCM, ssh.CipherAES128GCM}
	config.AddHostKey(s.keys.host)
	return config
}

// The reasons a key is refused, as the log and the client's banner say them.
const (
	refusedNotVMKey     = "not a key of the devbox"
	refusedNotHostKey   = "not a key of the server's own shell"
	refusedHostShellOff = "the server's own shell is off"
	refusedNotUser      = "not the devbox user"
)

// publicKey decides on a key offered for user.
func (s *sshServer) publicKey(user string, key ssh.PublicKey) (*ssh.Permissions, error) {
	settings := s.g.settings()
	if settings != nil && user == hostShellUser {
		if settings.host.HostShell == nil {
			return nil, errors.New(refusedHostShellOff)
		}
		return s.hostShellKey(key)
	}
	if settings == nil || user != settings.host.User {
		return nil, errors.New(refusedNotUser)
	}
	fingerprint := ssh.FingerprintSHA256(key)
	if !strongKey(key) || !s.lets(fingerprint) {
		// A computer that was let in a moment ago logs in at once, not at the next look at
		// the file.
		s.reloadKeys()
		if !strongKey(key) || !s.lets(fingerprint) {
			return nil, errors.New(refusedNotVMKey)
		}
	}
	return &ssh.Permissions{Extensions: map[string]string{"fingerprint": fingerprint}}, nil
}

// refusedBanner is the one line a client is sent when its key is refused: where it may not go,
// why, and the command that lets a device in.
func (s *sshServer) refusedBanner(user, reason string) string {
	where := user + "@"
	if host := s.trust.hostName(); host != "" {
		where += host
	} else {
		where += " this server"
	}
	if reason == refusedNotUser {
		if settings := s.g.settings(); settings != nil {
			reason += ", which is " + settings.host.User + "@ (and host@ for the server itself)"
		}
	}
	return "This key may not reach " + where + " (" + reason + "). On the server: " + s.g.command() + " pair\n"
}

// serve handles one connection from its first byte to its end.
func (s *sshServer) serve(ctx context.Context, conn net.Conn, source string) {
	defer conn.Close() //nolint:errcheck // closing a finished connection
	// Connections that have not logged in yet are few per address and bounded in all, and
	// have seconds to do it: nobody ties the gateway up by connecting and saying nothing.
	if fromInternet(source) && !s.trust.isHouse(source) {
		s.outsideAt.Store(s.g.now().UnixMilli())
	}
	switch s.guard.admit(source, s.g.now(), s.g.t.SSHPending) {
	case guardAdmit:
	case guardBanned:
		return // logged when it was banned; not again for every connection
	case guardTooFast:
		s.g.log.Warn("ssh: turned away a connection", "from", source, "reason", "too many connections in a minute")
		return
	default:
		s.g.log.Warn("ssh: turned away a connection", "from", source, "reason", "too many connections logging in at once")
		return
	}
	_ = conn.SetDeadline(time.Now().Add(s.g.t.SSHHandshake))
	var tried loginAttempt
	client, channels, requests, err := ssh.NewServerConn(conn, s.config(conn, &tried))
	if err != nil {
		// Not SSH, not authenticated, or too slow: nothing was woken and nothing reached.
		s.notLoggedIn(ctx, source, &tried, err, sameHost(conn))
		return
	}
	s.guard.loggedIn(source, s.g.now())
	_ = conn.SetDeadline(time.Time{})
	// Counted where it is checked: what comes before the session is in its map writes to the disk,
	// and a second login meanwhile would find the same room.
	s.mu.Lock()
	full := s.loggedIn >= sshSessionsMax
	if !full {
		s.loggedIn++
	}
	s.mu.Unlock()
	if full {
		s.g.log.Warn("ssh: turned away a connection that logged in", "from", source, "reason", fmt.Sprintf("%d are open already", sshSessionsMax))
		_ = client.Close()
		return
	}
	defer func() {
		s.mu.Lock()
		s.loggedIn--
		s.mu.Unlock()
	}()
	fingerprint := client.Permissions.Extensions["fingerprint"]
	if client.Permissions.Extensions["to"] == "host" {
		// When a key was last used is the same record for both lists: `devbox pair` waits on it.
		s.keys.markUsed(fingerprint, s.g.now())
		s.signed(fingerprint)
		s.serveHost(ctx, client, channels, requests, source)
		return
	}
	s.g.log.Info("ssh: logged in", "from", source, "key", fingerprint, "name", s.nameOf(fingerprint))

	// From here on the connection is the user's: it may wake the VM, and ends when the VM is
	// put to sleep. Logging in is not activity (the Rex app logs in whenever it is opened);
	// typing in a terminal is.
	tracked := s.g.track(conn, false)
	defer tracked.Close() //nolint:errcheck // closing a finished connection
	session := &sshSession{
		server: s, g: s.g, client: client, fingerprint: client.Permissions.Extensions["fingerprint"],
		connected: s.g.now(), ready: make(chan struct{}), failed: make(chan struct{}), gone: make(chan struct{}),
	}
	go func() {
		_ = client.Wait()
		close(session.gone)
	}()
	s.keys.markUsed(session.fingerprint, session.connected)
	s.signed(session.fingerprint)
	s.mu.Lock()
	s.sessions[session] = session.fingerprint
	s.mu.Unlock()
	defer func() {
		s.mu.Lock()
		delete(s.sessions, session)
		s.mu.Unlock()
		if a := s.g.apiNow(); session.mac && a != nil {
			a.Say("computer", nil)
		}
	}()
	session.run(ctx, channels, requests)
}

// notLoggedIn ends a connection that did not log in: it is logged and counted, and its address
// banned when what it and those before it did looks like an attack, unless it is the house's.
//
// local is a connection from this host itself: `devbox pair` and `doctor` asking about a key.
func (s *sshServer) notLoggedIn(ctx context.Context, source string, tried *loginAttempt, err error, local bool) {
	now := s.g.now()
	what := attempt{reason: tried.refusal}
	switch {
	case tried.accepted && local:
		// A key that may log in, without the proof that the client holds it: `devbox pair` and
		// `doctor` asking whether the gateway would let a key in. Nothing was guessed.
		s.guard.left(source, now)
		s.g.log.Info("ssh: a key that may log in was asked about", "from", source)
		return
	case tried.accepted:
		// A device offered a key that may log in and never signed with it: its agent has the
		// public half only. Nothing was guessed; said once for the connection.
		s.guard.left(source, now)
		name := s.nameOf(tried.key)
		if tried.toHost {
			name = s.keys.hostShell.name(tried.key)
		}
		if name == "" {
			name = tried.key
		}
		s.g.log.Warn("ssh: the key "+name+" was accepted, but the client never signed with it (its SSH agent may not hold the private key)", "from", source, "key", tried.key)
		s.mu.Lock()
		s.unsigned[tried.key] = Unsigned{Name: name, Fingerprint: tried.key, From: source, At: now.UnixMilli()}
		s.mu.Unlock()
		saveUnsigned(s.keys.dir, s.unsignedKeys())
		return
	case tried.offered && what.reason == "":
		what.reason = "its key was not accepted"
	case !tried.offered && tried.asked != "":
		what.suspicious, what.reason = true, "asked for "+tried.asked
	case !tried.offered && tried.asking:
		// A client without a key, or one that wants a password, which the gateway does not
		// offer: what a scanner that guesses passwords does.
		what.suspicious, what.reason = true, "offered no key"
	case !tried.offered:
		what.suspicious, what.reason = true, "did not try to log in"
	}
	if !tried.offered && !tried.asking && tried.asked == "" && s.houseNow(ctx, source) {
		// A connection from the house that only read the banner: a check, such as doctor's own
		// probe of port 22 through the router. Not a stranger, and not a failed login.
		s.guard.left(source, now)
		s.g.log.Info("ssh: the house read the banner and left (a check)", "from", source)
		return
	}
	s.g.log.Warn("ssh: a connection did not log in", "from", source, "reason", what.reason, "error", err)
	after := s.guard.failed(source, now, what)
	if after == "" {
		return
	}
	if s.houseNow(ctx, source) {
		s.g.log.Warn("ssh: did not ban the house's own address", "from", source, "after", after)
		return
	}
	yours := s.guard.ban(source, now, after, s.trust.inRange(source))
	if !yours {
		// A stranger: counted for the status, not pushed (sshguard.go).
		s.g.log.Info("ssh: banned an address", "from", source, "for", sshBanFor.String(), "after", after, "yours", false)
		return
	}
	s.g.log.Warn("ssh: banned an address", "from", source, "for", sshBanFor.String(), "after", after, "yours", true)
	s.pushBan(source, now, after)
}

// pushBan tells the user's phone about a ban of an address that could be theirs, once a day for
// each address, naming the command as the user types it (`moi devbox` under moi).
func (s *sshServer) pushBan(source string, now time.Time, after string) {
	settings := s.g.settings()
	if settings == nil || !s.g.pushesTo(settings) {
		return
	}
	s.mu.Lock()
	last, told := s.notified[source]
	if told && now.Sub(last) < 24*time.Hour {
		s.mu.Unlock()
		return
	}
	for addr, at := range s.notified {
		if now.Sub(at) >= 24*time.Hour {
			delete(s.notified, addr)
		}
	}
	s.notified[source] = now
	s.mu.Unlock()
	s.g.sendPush(settings.ntfy, push{
		title:    "SSH: banned " + source,
		body:     fmt.Sprintf("%s may not connect until %s, after %s. A key that is let in came from it before. If it is yours, on the server: %s ssh unban %s", source, clock(now.Add(sshBanFor)), after, s.g.command(), source),
		priority: 3,
		tags:     []string{"no_entry"},
	})
}

// problems are the SSH server's health problems, for /__devbox/health.
func (s *sshServer) problems(now time.Time, within time.Duration) []string {
	s.mu.Lock()
	defer s.mu.Unlock()
	var problems []string
	if !s.health.rejectedAt.IsZero() && now.Sub(s.health.rejectedAt) < within {
		problems = append(problems, "the VM rejected the gateway's SSH key")
	}
	if s.health.hostKeyChanged {
		problems = append(problems, "the VM's SSH host key changed")
	}
	return problems
}

// sshSession is one authenticated client connection and, once the VM answers, the connection
// to the VM it is relayed over.
type sshSession struct {
	server      *sshServer
	g           *Gateway
	client      *ssh.ServerConn
	fingerprint string
	connected   time.Time

	mu       sync.Mutex
	upstream ssh.Conn
	first    *waitingChannel // the first session channel opened while waiting: where the wake is shown
	display  *wakeDisplay    // the wake as shown on it, once the client has said what it wants
	gone     chan struct{}   // closed when the client's connection ends
	ready    chan struct{}   // closed when upstream is set
	failed   chan struct{}   // closed when there will be no upstream
	mac      bool            // it offers a Mac to the agents (computers.go)
	about    string          // what that Mac says it has
	once     sync.Once
}

func (s *sshSession) close() {
	_ = s.client.Close()
	s.mu.Lock()
	upstream := s.upstream
	s.mu.Unlock()
	if upstream != nil {
		_ = upstream.Close()
	}
}

// waitingChannel is a session channel the client opened before the VM was ready.
type waitingChannel struct {
	channel ssh.Channel
	mu      sync.Mutex
	started bool              // a shell, exec or subsystem request has arrived
	pty     bool              // a pty was asked for before it
	term    string            // the TERM of that pty
	env     map[string]string // variables the client sent
}

func (w *waitingChannel) hasPty() bool {
	w.mu.Lock()
	defer w.mu.Unlock()
	return w.pty
}

// note looks at a queued request for what the wake display needs to know.
func (w *waitingChannel) note(request *ssh.Request) {
	w.mu.Lock()
	defer w.mu.Unlock()
	switch request.Type {
	case "pty-req":
		var pty struct {
			Term string
			Rest []byte `ssh:"rest"`
		}
		if ssh.Unmarshal(request.Payload, &pty) == nil {
			w.pty, w.term = true, pty.Term
		}
	case "env":
		var env struct{ Name, Value string }
		if ssh.Unmarshal(request.Payload, &env) == nil {
			w.env[env.Name] = env.Value
		}
	case "shell", "exec", "subsystem":
		w.started = true
	}
}

func (s *sshSession) run(ctx context.Context, channels <-chan ssh.NewChannel, requests <-chan *ssh.Request) {
	defer s.close()
	go s.clientRequests(requests)
	go func() {
		for channel := range channels {
			go s.clientChannel(channel)
		}
	}()

	upstream, upChannels, upRequests, err := s.connect(ctx)
	if err != nil {
		s.once.Do(func() { close(s.failed) })
		return
	}
	s.mu.Lock()
	s.upstream = upstream
	s.mu.Unlock()
	close(s.ready)
	go s.upstreamRequests(upRequests)
	go func() {
		for channel := range upChannels {
			go s.upstreamChannel(channel)
		}
	}()
	// Either side ending ends the session.
	ended := make(chan struct{}, 2)
	go func() { _ = s.client.Wait(); ended <- struct{}{} }()
	go func() { _ = upstream.Wait(); ended <- struct{}{} }()
	select {
	case <-ended:
	case <-ctx.Done():
	}
}

// vmAnswers reports whether the VM runs and its SSH server sends its banner.
func (s *sshSession) vmAnswers(ctx context.Context) bool {
	settings := s.g.settings()
	if settings == nil {
		return false
	}
	if view := s.g.view.Load(); !view.running || view.phase == PhaseStopping {
		return false
	}
	return s.g.sshReady(ctx, settings)
}

// connect waits for the VM, waking it if it sleeps and showing that to the client, and logs
// in to it.
func (s *sshSession) connect(ctx context.Context) (ssh.Conn, <-chan ssh.NewChannel, <-chan *ssh.Request, error) {
	if !s.vmAnswers(ctx) && s.asleep() {
		if err := s.held(ctx); err != nil {
			return nil, nil, nil, err
		}
	}
	if !s.vmAnswers(ctx) {
		if err := s.wait(ctx); err != nil {
			return nil, nil, nil, err
		}
	}
	upstream, channels, requests, err := s.dial(ctx)
	if err != nil {
		s.g.log.Warn("ssh: no connection to the devbox", "error", err)
		if s.display == nil {
			s.tell(func(display *wakeDisplay) { s.display = display })
		}
		if s.display != nil {
			s.display.failed(err.Error())
		}
		return nil, nil, nil, err
	}
	return upstream, channels, requests, nil
}

// sshAsleep is what a terminal that logs in to the sleeping devbox is told: it wakes it with a key.
const sshAsleep = "devbox is asleep. Press Enter to wake it, or close this.\r\n"

// heldLook is how long a login is given to open its session and say whether it has a terminal.
const heldLook = 2 * time.Second

// asleep reports whether the VM sleeps, or is going to sleep, and nothing is waking it.
func (s *sshSession) asleep() bool {
	v := s.g.view.Load()
	return (!v.running || v.phase == PhaseStopping) && v.phase != PhaseWaking
}

// held keeps a login to the sleeping devbox from waking it: only someone at a terminal does,
// with a key (ARCHITECTURE.md § The gateway's SSH server). A session with a terminal is told so
// and wakes it with a key. Anything else (the Rex app back in front, a client that reconnects by
// itself) gets no byte, and waits until the devbox wakes for another reason, or it leaves.
func (s *sshSession) held(ctx context.Context) error {
	first := s.started(ctx)
	said := s.who() + " tried to reconnect: it stays asleep until you open a terminal or the editor"
	s.g.mu.Lock()
	s.g.decideOncePerSleep(DecisionHeld, said)
	s.g.mu.Unlock()
	var pressed chan struct{}
	if first != nil && first.hasPty() {
		// Someone at a terminal, before the save: the sleep is called off at once.
		s.g.mu.Lock()
		calledOff := s.g.callOff("`ssh devbox` from " + s.who())
		left := s.g.saveLeft()
		s.g.mu.Unlock()
		if calledOff {
			return nil
		}
		if s.g.view.Load().saving {
			return s.heldDuringSave(ctx, first, left)
		}
		_, _ = io.WriteString(first.channel, sshAsleep)
		pressed = make(chan struct{})
		go func() {
			key := make([]byte, 1)
			if n, _ := first.channel.Read(key); n > 0 {
				close(pressed)
			}
		}()
	}
	for {
		if !s.asleep() {
			return nil // woken for another reason while it waited
		}
		select {
		case <-pressed:
			return nil
		case <-s.gone:
			return errors.New("the client left")
		case <-ctx.Done():
			return ctx.Err()
		case <-time.After(s.g.t.Probe * 4):
		}
	}
}

// heldDuringSave tells a terminal that logs in while the memory is being saved that this cannot
// be stopped, and an Enter at once that it wakes as soon as the save ends: otherwise nothing
// would show for the whole save.
func (s *sshSession) heldDuringSave(ctx context.Context, first *waitingChannel, left time.Duration) error {
	_, _ = io.WriteString(first.channel, savingText(left)+".\r\nPress Enter to wake it as soon as the save ends, or close this.\r\n")
	pressed := make(chan struct{})
	go func() {
		key := make([]byte, 1)
		if n, _ := first.channel.Read(key); n > 0 {
			close(pressed)
		}
	}()
	select {
	case <-pressed:
		s.g.mu.Lock()
		left = s.g.saveLeft()
		s.g.mu.Unlock()
		_, _ = io.WriteString(first.channel, strings.ToUpper(wakeAfterText(left)[:1])+wakeAfterText(left)[1:]+".\r\n")
		return nil
	case <-s.gone:
		return errors.New("the client left")
	case <-ctx.Done():
		return ctx.Err()
	}
}

// started waits, a moment at most, for the client's first session to say what it wants, and
// returns it; nil when it opened none (a forward alone).
func (s *sshSession) started(ctx context.Context) *waitingChannel {
	deadline := time.Now().Add(heldLook)
	for time.Now().Before(deadline) {
		s.mu.Lock()
		first := s.first
		s.mu.Unlock()
		if first != nil {
			first.mu.Lock()
			started := first.started
			first.mu.Unlock()
			if started {
				return first
			}
		}
		select {
		case <-ctx.Done():
			return nil
		case <-s.gone:
			return nil
		case <-time.After(20 * time.Millisecond):
		}
	}
	return nil
}

// dial opens the gateway's own SSH connection to the VM for this session.
func (s *sshSession) dial(ctx context.Context) (ssh.Conn, <-chan ssh.NewChannel, <-chan *ssh.Request, error) {
	return s.server.dialVM(ctx)
}

// dial opens the gateway's own SSH connection to the VM: to the address in the config, to the
// host key recorded there and no other, as the VM's user, with the gateway's upstream key.
func (s *sshServer) dialVM(ctx context.Context) (ssh.Conn, <-chan ssh.NewChannel, <-chan *ssh.Request, error) {
	settings := s.g.settings()
	if settings == nil {
		return nil, nil, nil, errors.New("devbox is not set up")
	}
	var pinned ssh.PublicKey
	if recorded := settings.host.VM.SSHHostKey; recorded != nil {
		pinned, _, _, _, _ = ssh.ParseAuthorizedKey([]byte(*recorded))
	}
	config := &ssh.ClientConfig{
		User:    settings.host.User,
		Auth:    []ssh.AuthMethod{ssh.PublicKeys(s.keys.upstream)},
		Timeout: s.g.t.ProbeTimeout,
		HostKeyCallback: func(_ string, _ net.Addr, key ssh.PublicKey) error {
			switch {
			case pinned == nil:
				return errNoHostKey
			case !bytes.Equal(pinned.Marshal(), key.Marshal()):
				return errHostKeyChanged
			}
			return nil
		},
	}
	if pinned != nil {
		config.HostKeyAlgorithms = []string{pinned.Type()}
	}
	conn, err := (&net.Dialer{Timeout: s.g.t.ProbeTimeout}).DialContext(ctx, "tcp", settings.ssh)
	if err != nil {
		return nil, nil, nil, fmt.Errorf("the devbox's SSH server cannot be reached: %w", err)
	}
	_ = conn.SetDeadline(time.Now().Add(10 * s.g.t.ProbeTimeout))
	upstream, channels, requests, err := ssh.NewClientConn(conn, settings.ssh, config)
	health := &s.health
	s.mu.Lock()
	defer s.mu.Unlock()
	if err != nil {
		_ = conn.Close()
		switch {
		case errors.Is(err, errHostKeyChanged) || strings.Contains(err.Error(), errHostKeyChanged.Error()):
			health.hostKeyChanged = true
			return nil, nil, nil, errors.New("the devbox's SSH host key is not the one `devbox up` recorded; run `devbox up` on the server if the devbox was rebuilt")
		case errors.Is(err, errNoHostKey) || strings.Contains(err.Error(), errNoHostKey.Error()):
			return nil, nil, nil, errors.New("the devbox's SSH host key is not recorded yet; run `devbox up` on the server")
		case strings.Contains(err.Error(), "unable to authenticate"):
			health.rejectedAt = s.g.now()
			return nil, nil, nil, errors.New("the devbox rejected the gateway's SSH key; run `devbox up` on the server")
		}
		return nil, nil, nil, fmt.Errorf("the devbox's SSH server did not accept the gateway: %w", err)
	}
	_ = conn.SetDeadline(time.Time{})
	health.rejectedAt, health.hostKeyChanged = time.Time{}, false
	return upstream, channels, requests, nil
}

// tell runs what on the display of the wake, if the client has a session to show it on.
func (s *sshSession) tell(what func(*wakeDisplay)) {
	s.mu.Lock()
	first := s.first
	s.mu.Unlock()
	if first == nil {
		return
	}
	first.mu.Lock()
	started, pty, term, env := first.started, first.pty, first.term, first.env
	first.mu.Unlock()
	if !started {
		return
	}
	display := &wakeDisplay{channel: first.channel, interactive: pty}
	if pty {
		display.screen = &bootScreen{term: terminalOf(term, env)}
	}
	if settings := s.g.settings(); settings != nil {
		display.codeHost = hostOf(settings.host.HTTP.Host)
	}
	what(display)
}

// wakeDisplay writes the wake to the client's first session when it has a terminal. A
// session without one gets no byte the VM did not send: the Rex app speaks its own protocol
// over it, and one stray byte breaks it.
type wakeDisplay struct {
	channel     ssh.Channel
	interactive bool
	screen      *bootScreen
	codeHost    string
}

func (d *wakeDisplay) show(view bootView) {
	if d.interactive {
		_, _ = io.WriteString(d.channel, d.screen.draw(view))
	}
}

// failed says why there will be no session, and ends it with exit status 255.
func (d *wakeDisplay) failed(reason string) {
	if d.interactive {
		if !d.screen.ended || !d.screen.header {
			// Nothing on the screen says why yet.
			_, _ = io.WriteString(d.channel, "devbox: "+reason+"\r\n")
		}
		if d.screen.header {
			_, _ = io.WriteString(d.channel, d.screen.failure(d.codeHost))
		}
	}
	_, _ = d.channel.SendRequest("exit-status", false, binary.BigEndian.AppendUint32(nil, 255))
	_ = d.channel.Close()
}

// who is the name the session's key was paired under, or its fingerprint.
func (s *sshSession) who() string {
	if name := s.server.nameOf(s.fingerprint); name != "" {
		return name
	}
	return s.fingerprint
}

// wakeCause is what the history and the awake page say began a wake from this login: the
// Rex app reconnecting, by itself in the background too, or another SSH client, with the name
// its key was paired under.
func (s *sshSession) wakeCause() string {
	name := s.who()
	if strings.Contains(strings.ToLower(string(s.client.ClientVersion())), "rex") {
		return "Rex (" + name + ") reconnected"
	}
	return "an SSH login (" + name + ")"
}

// wait wakes the VM and waits until its SSH server answers, drawing the wake for the client.
func (s *sshSession) wait(ctx context.Context) error {
	s.g.RequestWake("ssh", s.wakeCause())
	started := s.g.now()
	timeout := 180 * time.Second
	if settings := s.g.settings(); settings != nil && settings.wakeTimeout > 0 {
		timeout = settings.wakeTimeout // ssh.wake_timeout
	}
	deadline := time.Now().Add(timeout)
	var sshSince time.Time
	for {
		answers := s.vmAnswers(ctx)
		view, failure := s.view(started, &sshSince, answers)
		if s.display == nil {
			s.tell(func(d *wakeDisplay) { s.display = d })
		}
		display := s.display
		timedOut := !answers && failure == "" && time.Now().After(deadline)
		if timedOut {
			failure = "the devbox's SSH server did not answer in " + waited(timeout)
			view.SSH = bootPhase{State: phaseFailed, Error: failure}
			if view.VM.State != phaseDone {
				view.VM, view.SSH = bootPhase{State: phaseFailed, Error: failure}, bootPhase{}
			}
		}
		if display != nil {
			display.show(view)
		}
		switch {
		case failure != "":
			if display != nil {
				display.failed(failure)
			}
			return errors.New(failure)
		case answers:
			// The screen has ended with its Ready line (view.Ready): only then is the
			// session the VM's.
			return nil
		}
		select {
		case <-ctx.Done():
			return ctx.Err()
		case <-time.After(min(sshRedraw, s.g.t.Probe*4)):
		}
		select {
		case <-s.gone:
			return errors.New("the client left")
		default:
		}
	}
}

// isClosed reports whether c is closed, without waiting.
func isClosed(c <-chan struct{}) bool {
	select {
	case <-c:
		return true
	default:
		return false
	}
}

// readyOnce is s.ready until the upstream is known, then nil, so that a select no longer
// wakes on it.
func (s *sshSession) readyOnce(upstream ssh.Conn) <-chan struct{} {
	if upstream != nil {
		return nil
	}
	return s.ready
}

// waited is a timeout as a person says it.
func waited(d time.Duration) string {
	if d >= time.Minute && d%time.Minute == 0 {
		if minutes := int(d / time.Minute); minutes > 1 {
			return fmt.Sprintf("%d minutes", minutes)
		}
		return "a minute"
	}
	return d.String()
}

// view is the wake as this connection sees it now; failure is set when the wake cannot go on.
func (s *sshSession) view(started time.Time, sshSince *time.Time, answers bool) (view bootView, failure string) {
	now := s.g.now()
	status := s.g.status()
	view.Kind = WakeRestore
	wake := status.Wake
	if wake == nil {
		// Before the wake has begun: what past restores took, the VM's start and its SSH.
		typical := status.Typical.Restore.Phases
		eta := time.Duration(typical.Start) * time.Millisecond
		view.VM = bootPhase{State: phaseActive, Elapsed: now.Sub(started), ETA: eta}
		view.ETA = eta + max(time.Second, time.Duration(typical.SSH)*time.Millisecond)
		return view, ""
	}
	if wake.Kind == WakeCold {
		view.Kind = WakeCold
	}
	requested := time.UnixMilli(int64(wake.RequestedAt))
	view.Joined = started.Sub(requested) > time.Second
	estimate := time.Duration(wake.ETA.Phases.Start) * time.Millisecond
	sshEstimate := max(time.Second, time.Duration(wake.ETA.Phases.SSH)*time.Millisecond)
	switch timing := wake.Phases.Start; {
	case timing == nil:
		view.VM = bootPhase{State: phaseActive, Elapsed: now.Sub(requested), ETA: estimate}
	case timing.End == nil && answers:
		// Its SSH answers before the start phase ends, which sets the VM's clock over that SSH:
		// the VM is up. The screen ends with its Ready line before the session is the VM's, so
		// that the login banner never runs into a VM line still drawn as under way.
		view.VM = bootPhase{State: phaseDone, Elapsed: now.Sub(time.UnixMilli(int64(timing.Start)))}
		view.Waited = max(0, time.UnixMilli(int64(timing.Start)).Sub(requested))
		if sshSince.IsZero() {
			*sshSince = now
		}
	case timing.End == nil:
		elapsed := now.Sub(time.UnixMilli(int64(timing.Start)))
		view.VM = bootPhase{State: phaseActive, Elapsed: elapsed, ETA: max(0, estimate-elapsed)}
	default:
		took := time.Duration(*timing.End-timing.Start) * time.Millisecond
		if timing.Skipped != nil && *timing.Skipped {
			took = 0
		}
		view.VM = bootPhase{State: phaseDone, Elapsed: took}
		view.Waited = max(0, time.UnixMilli(int64(timing.Start)).Sub(requested))
		if sshSince.IsZero() {
			*sshSince = time.UnixMilli(int64(*timing.End))
			if sshSince.Before(started) {
				*sshSince = started
			}
		}
	}
	if view.VM.State == phaseDone {
		elapsed := now.Sub(*sshSince)
		view.SSH = bootPhase{State: phaseActive, Elapsed: elapsed, ETA: max(0, sshEstimate-elapsed)}
		if answers {
			s.g.sshAnswered(wake.ID, elapsed)
			view.SSH = bootPhase{State: phaseDone, Elapsed: elapsed}
			// One clock from the request: its parts add up to it.
			view.Ready, view.Total = true, now.Sub(requested)
		}
	} else if wake.Error != nil {
		// The VM did not start. (A wake that fails later, because the editor does not come
		// up, does not keep SSH from working.)
		view.VM = bootPhase{State: phaseFailed, Error: *wake.Error}
		return view, *wake.Error
	}
	view.ETA = view.VM.ETA + sshEstimate
	if view.VM.State == phaseDone {
		view.ETA = view.SSH.ETA
	}
	return view, ""
}

// sshAnswered records, for the wake's history, how long the VM's SSH server took to answer after
// it started: the first login that saw it says.
func (g *Gateway) sshAnswered(id string, after time.Duration) {
	g.mu.Lock()
	defer g.mu.Unlock()
	w := g.wake
	if w == nil || w.id != id || w.sshAfter != 0 {
		return
	}
	w.sshAfter = max(1, int(after.Milliseconds()))
	// A wake that ended first has its record already: it gets the SSH wait too.
	if !w.done || len(g.history) == 0 {
		return
	}
	if last := &g.history[len(g.history)-1]; last.At == w.requestedAt.UnixMilli() {
		last.Phases[StepSSH] = w.sshAfter
		g.writeState(historyFile, g.history)
	}
}

// clientChannel relays a channel the client opens. Before the VM is ready the channel is
// accepted here and its requests wait; they are replayed, in order, when the VM answers.
func (s *sshSession) clientChannel(asked ssh.NewChannel) {
	asked = macChannel{asked, s}
	s.mu.Lock()
	upstream := s.upstream
	s.mu.Unlock()
	session := asked.ChannelType() == "session"
	if upstream != nil && (!session || isClosed(s.g.heldUntil())) {
		opened, openedRequests, err := upstream.OpenChannel(asked.ChannelType(), asked.ExtraData())
		if err != nil {
			reject(asked, err)
			return
		}
		channel, requests, err := asked.Accept()
		if err != nil {
			_ = opened.Close()
			return
		}
		pipe(s.g, channel, requests, opened, openedRequests, activityOf(asked.ChannelType(), asked.ExtraData()), false, s.who())
		return
	}

	channel, requests, err := asked.Accept()
	if err != nil {
		return
	}
	waiting := &waitingChannel{channel: channel, env: map[string]string{}}
	if session {
		s.mu.Lock()
		if s.first == nil {
			s.first = waiting
		}
		s.mu.Unlock()
	}
	// Held until the VM's SSH server answers; a session without a terminal (the Rex app's
	// channels) until Rex answers as well, released with every other held channel at once.
	var queued []*ssh.Request
	var held <-chan struct{}
	for {
		if upstream != nil {
			if !session || waiting.hasPty() {
				break
			}
			if held == nil {
				held = s.g.heldUntil()
			}
			if isClosed(held) {
				break
			}
		}
		select {
		case <-held: // nil, and so never ready, until the VM's SSH server answers
		case request, open := <-requests:
			if !open {
				return // the client closed it while it waited
			}
			waiting.note(request)
			queued = append(queued, request)
			// Answered now, for the VM: a client that waits for each answer before it sends
			// the next request would otherwise never get as far as asking for its shell.
			if request.WantReply {
				_ = request.Reply(true, nil)
			}
		case <-s.readyOnce(upstream):
			s.mu.Lock()
			upstream = s.upstream
			s.mu.Unlock()
		case <-s.failed:
			_ = channel.Close()
			return
		case <-s.gone:
			return
		}
	}
	opened, openedRequests, err := upstream.OpenChannel(asked.ChannelType(), asked.ExtraData())
	if err != nil {
		// The VM's reason, on a channel the gateway had said yes to.
		var refused *ssh.OpenChannelError
		reason := err.Error()
		if errors.As(err, &refused) {
			reason = refused.Message
		}
		if waiting.hasPty() { // without a terminal, no byte the VM did not send
			_, _ = io.WriteString(channel, "devbox: the devbox refused the channel: "+reason+"\r\n")
		}
		_, _ = channel.SendRequest("exit-status", false, binary.BigEndian.AppendUint32(nil, 255))
		_ = channel.Close()
		return
	}
	for _, request := range queued {
		if request.Type == "x11-req" {
			continue
		}
		ok, err := opened.SendRequest(request.Type, true, request.Payload)
		starts := request.Type == "shell" || request.Type == "exec" || request.Type == "subsystem"
		if (err != nil || !ok) && starts {
			// The gateway said yes to it while the VM was not there to ask.
			if waiting.hasPty() {
				_, _ = io.WriteString(channel, "devbox: the devbox refused the "+request.Type+" request\r\n")
			}
			_, _ = channel.SendRequest("exit-status", false, binary.BigEndian.AppendUint32(nil, 255))
			_ = channel.Close()
			_ = opened.Close()
			return
		}
	}
	pipe(s.g, channel, requests, opened, openedRequests, activityOf(asked.ChannelType(), asked.ExtraData()), waiting.hasPty(), s.who())
}

// upstreamChannel relays a channel the VM opens: a forwarded connection, the agent.
func (s *sshSession) upstreamChannel(asked ssh.NewChannel) {
	opened, openedRequests, err := s.client.OpenChannel(asked.ChannelType(), asked.ExtraData())
	if err != nil {
		reject(asked, err)
		return
	}
	channel, requests, err := asked.Accept()
	if err != nil {
		_ = opened.Close()
		return
	}
	// What the VM sends the client is not the client's input: nothing to count.
	pipe(s.g, opened, openedRequests, channel, requests, notActivity, false, "")
}

// reject refuses a channel with the reason the other side gave.
func reject(asked ssh.NewChannel, err error) {
	var refused *ssh.OpenChannelError
	if errors.As(err, &refused) {
		_ = asked.Reject(refused.Reason, refused.Message)
		return
	}
	_ = asked.Reject(ssh.ConnectionFailed, err.Error())
}

// forward sends a channel request on to the other side and answers it with that side's answer.
func forward(to ssh.Channel, request *ssh.Request) {
	if request.Type == "x11-req" {
		if request.WantReply {
			_ = request.Reply(false, nil)
		}
		return
	}
	ok, err := to.SendRequest(request.Type, request.WantReply, request.Payload)
	if request.WantReply {
		_ = request.Reply(ok && err == nil, nil)
	}
}

// activity says what of a channel's input from the client is the user using the devbox. The
// Rex app's channels (commands without a terminal, or a forward of the Rex server's socket) are
// not: an app left open must not keep the VM awake; the agents it runs do, through `devbox busy`.
type activity int

const (
	notActivity   activity = iota
	terminalInput          // a session: any input once it has a terminal
	bulkInput              // a forwarded port or socket: its bytes, like the editor's
)

// counted passes what the client sends on, and counts it as activity.
type counted struct {
	to       io.Writer
	g        *Gateway
	kind     activity
	terminal *atomic.Bool // for terminalInput: the session asked for a pty
	who      string       // whose session, for the cause of the countdown's restart
}

func (c counted) Write(p []byte) (int, error) {
	n, err := c.to.Write(p)
	switch {
	case c.kind == bulkInput:
		c.g.minuteBytes.Add(int64(n))
	case c.kind == terminalInput && c.terminal.Load() && n > 0:
		c.g.markActivity(ActivitySSHVM, "typing in a terminal of the devbox ("+c.who+")")
	}
	return n, err
}

// activityOf is how a channel counts, by its type and what it was opened with.
func activityOf(channelType string, extra []byte) activity {
	switch channelType {
	case "session":
		return terminalInput
	case "direct-streamlocal@openssh.com":
		if toRex(extra) {
			return notActivity
		}
		return bulkInput
	case "direct-tcpip", "forwarded-tcpip", "forwarded-streamlocal@openssh.com":
		return bulkInput
	}
	return notActivity
}

// toRex reports whether a forward of a socket leads to the Rex server's (`rex/server.sock` in a
// runtime directory: /run/user/<uid>, /run or /var/run). The Rex client of a computer reaches
// the server that way, where the phone's app runs a command without a terminal, and it talks
// there by itself: it sizes its terminals and makes its connections again whenever something
// is drawn in one. That is the app's, never the user working. Typing in a Rex terminal is
// counted in the VM, by `devbox busy` and the wait of `devbox nudge`.
func toRex(extra []byte) bool {
	var target struct {
		Path     string
		Reserved string
		Zero     uint32
	}
	if err := ssh.Unmarshal(extra, &target); err != nil {
		return false
	}
	return strings.HasSuffix(filepath.Clean(target.Path), "/rex/server.sock")
}

// pipe copies a channel between the client's side and the VM's side (or the host's) until both
// directions are over: data, standard error, requests, the end of input and the close.
//
// who names whose session it is, for the cause of the idle countdown's restart.
func pipe(g *Gateway, client ssh.Channel, clientRequests <-chan *ssh.Request, vm ssh.Channel, vmRequests <-chan *ssh.Request, kind activity, pty bool, who string) {
	terminal := &atomic.Bool{}
	terminal.Store(pty)
	if pty && kind == terminalInput {
		g.personAtTerminal(who)
	}
	var toVM io.Writer = vm
	if kind != notActivity {
		toVM = counted{to: vm, g: g, kind: kind, terminal: terminal, who: who}
	}
	// The VM answers a request before it sends what follows from it (the exit status of a
	// command that is over at once, the close): the client must get them in that order too.
	// So an answer that is on its way to the client is waited for before anything else of the
	// VM's is sent after it.
	var order sync.Mutex
	// Both streams of a direction end before its end is passed on: the library's channel
	// does not take a write and the end of writing at the same time.
	var fromVM, vmOutput, clientOutput sync.WaitGroup
	fromVM.Add(2)
	vmOutput.Add(2)
	clientOutput.Add(2)
	go func() {
		defer vmOutput.Done()
		_, _ = io.Copy(client, vm)
	}()
	go func() {
		defer vmOutput.Done()
		_, _ = io.Copy(client.Stderr(), vm.Stderr())
	}()
	go func() {
		defer fromVM.Done()
		vmOutput.Wait()
		_ = client.CloseWrite()
	}()
	go func() {
		defer fromVM.Done()
		for request := range vmRequests {
			order.Lock()
			forward(client, request) // the exit status comes this way, before the close
			order.Unlock()
		}
	}()
	go func() {
		defer clientOutput.Done()
		_, _ = io.Copy(toVM, client)
	}()
	go func() {
		defer clientOutput.Done()
		_, _ = io.Copy(vm.Stderr(), client.Stderr())
	}()
	sent := make(chan struct{})
	go func() {
		clientOutput.Wait()
		_ = vm.CloseWrite()
		close(sent)
	}()
	go func() {
		for request := range clientRequests {
			if request.Type == "pty-req" {
				if kind == terminalInput && !terminal.Swap(true) {
					g.personAtTerminal(who)
				}
				terminal.Store(true)
			}
			order.Lock()
			forward(vm, request)
			order.Unlock()
		}
		// The client closed the channel: once what it sent is through, so is the VM's side.
		<-sent
		_ = vm.Close()
	}()
	// The VM's side is over when its output has ended and its last request is through.
	fromVM.Wait()
	order.Lock()
	_ = client.Close()
	order.Unlock()
}

// clientRequests relays the client's connection-wide requests: port forwards and the like.
func (s *sshSession) clientRequests(requests <-chan *ssh.Request) {
	for request := range requests {
		if request.Type == "keepalive@openssh.com" {
			if request.WantReply {
				_ = request.Reply(true, nil)
			}
			continue
		}
		s.mu.Lock()
		upstream := s.upstream
		s.mu.Unlock()
		if upstream == nil {
			select {
			case <-s.ready:
				s.mu.Lock()
				upstream = s.upstream
				s.mu.Unlock()
			case <-s.failed:
				if request.WantReply {
					_ = request.Reply(false, nil)
				}
				continue
			}
		}
		mac := offersMac(request)
		if mac && !s.mayOfferMac() {
			_ = request.Reply(false, nil)
			continue
		}
		ok, answer, err := upstream.SendRequest(request.Type, request.WantReply, request.Payload)
		if request.WantReply {
			_ = request.Reply(ok && err == nil, answer)
		}
		if mac && ok && err == nil {
			s.isMac(true, "")
		}
	}
}

// upstreamRequests relays the VM's connection-wide requests to the client.
func (s *sshSession) upstreamRequests(requests <-chan *ssh.Request) {
	for request := range requests {
		// The VM's host keys are not the client's business: it knows the gateway's.
		if strings.HasPrefix(request.Type, "hostkeys-") {
			if request.WantReply {
				_ = request.Reply(false, nil)
			}
			continue
		}
		ok, answer, err := s.client.SendRequest(request.Type, request.WantReply, request.Payload)
		if request.WantReply {
			_ = request.Reply(ok && err == nil, answer)
		}
	}
}

// sshLoop accepts connections on the TCP listener of the SSH server.
func (g *Gateway) sshLoop(ctx context.Context) {
	go func() {
		<-ctx.Done()
		_ = g.opt.SSH.Close()
	}()
	for {
		conn, err := g.opt.SSH.Accept()
		if err != nil {
			return
		}
		source, _, err := net.SplitHostPort(conn.RemoteAddr().String())
		if err != nil {
			source = conn.RemoteAddr().String()
		}
		go func() {
			sshd := g.sshd.Load()
			if sshd == nil {
				_ = conn.Close()
				return
			}
			sshd.serve(ctx, conn, source)
		}()
	}
}

// sshReady reports whether sshd in the VM answers with its banner. A port that accepts
// connections is not proof: after a restore the kernel accepts before sshd is back.
func (g *Gateway) sshReady(ctx context.Context, s *settings) bool {
	conn, err := (&net.Dialer{Timeout: g.t.ProbeTimeout}).DialContext(ctx, "tcp", s.ssh)
	if err != nil {
		return false
	}
	defer conn.Close() //nolint:errcheck // a probe
	_ = conn.SetReadDeadline(time.Now().Add(g.t.ProbeTimeout))
	banner := make([]byte, 4)
	if _, err := io.ReadFull(conn, banner); err != nil {
		return false
	}
	return strings.HasPrefix(string(banner), "SSH-")
}

// hostOf is a host of the config, which is always set once the config is loaded.
func hostOf(host *string) string {
	if host == nil {
		return ""
	}
	return *host
}

// sameHost reports whether conn comes from this host itself: from the loopback, the address it
// reached, or any other address of this host (which is what a connection to a Docker bridge's
// address comes from: fromThisHost has the measurement).
func sameHost(conn net.Conn) bool {
	remote, _, err := net.SplitHostPort(conn.RemoteAddr().String())
	if err != nil {
		return false
	}
	local, _, err := net.SplitHostPort(conn.LocalAddr().String())
	ip := net.ParseIP(remote)
	return ip != nil && (ip.IsLoopback() || err == nil && ip.Equal(net.ParseIP(local)) || ownAddress(ip))
}

// signed forgets that the key was once offered and never signed with: a login with it worked.
func (s *sshServer) signed(fingerprint string) {
	s.mu.Lock()
	_, was := s.unsigned[fingerprint]
	delete(s.unsigned, fingerprint)
	s.mu.Unlock()
	if was {
		saveUnsigned(s.keys.dir, s.unsignedKeys())
	}
}

// unsignedKeys is the last time each key was accepted from a device that never signed with it,
// newest first. Only the keys still let in: one the user removed is no device's any more.
func (s *sshServer) unsignedKeys() []Unsigned {
	s.mu.Lock()
	all := make([]Unsigned, 0, len(s.unsigned))
	for _, u := range s.unsigned {
		all = append(all, u)
	}
	s.mu.Unlock()
	list := make([]Unsigned, 0, len(all))
	for _, u := range all {
		if s.lets(u.Fingerprint) || s.keys.hostShell.allowedFingerprint(u.Fingerprint) {
			list = append(list, u)
		}
	}
	sort.Slice(list, func(i, j int) bool { return list[i].At > list[j].At })
	return list
}

// fromInternet reports whether addr is a public address: not the loopback, not a private or
// link-local one, and not one a provider shares among homes (100.64.0.0/10, CGNAT).
func fromInternet(addr string) bool {
	ip := net.ParseIP(addr)
	if ip == nil || !ip.IsGlobalUnicast() || ip.IsPrivate() {
		return false
	}
	_, shared, _ := net.ParseCIDR("100.64.0.0/10")
	return !shared.Contains(ip)
}
