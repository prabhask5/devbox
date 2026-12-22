package gateway

import (
	"strings"
	"testing"
	"time"
)

// Every transcript is what a terminal receives, byte for byte: the sequence of views a wake
// goes through, drawn one after the other.

const (
	ok     = "\x1b[38;5;114m✓\x1b[0m"
	dot    = "\x1b[38;5;75m●\x1b[0m"
	cross  = "\x1b[38;5;203m✗\x1b[0m"
	el     = "\x1b[K"
	muted  = "\x1b[38;5;245m"
	normal = "\x1b[0m"
)

func ms(n int) time.Duration { return time.Duration(n) * time.Millisecond }

func transcript(term terminal, views ...bootView) string {
	screen := &bootScreen{term: term}
	var out strings.Builder
	for _, view := range views {
		out.WriteString(screen.draw(view))
	}
	return out.String()
}

var xterm = terminalOf("xterm-256color", map[string]string{"LANG": "en_US.UTF-8"})

func active(elapsed, eta int) bootPhase {
	return bootPhase{State: phaseActive, Elapsed: ms(elapsed), ETA: ms(eta)}
}

func done(took int) bootPhase { return bootPhase{State: phaseDone, Elapsed: ms(took)} }

func check(t *testing.T, got, want string) {
	t.Helper()
	if got != want {
		t.Errorf("transcript:\n%q\nwant:\n%q", got, want)
	}
}

func TestTheTranscriptOfARestore(t *testing.T) {
	restore := WakeRestore
	got := transcript(xterm,
		bootView{Kind: restore, ETA: ms(6800), VM: active(0, 5800)},
		bootView{Kind: restore, ETA: ms(6800), VM: active(2100, 3700)},
		bootView{Kind: restore, ETA: ms(6800), VM: done(5800), SSH: active(0, 1000)},
		bootView{Kind: restore, ETA: ms(6800), VM: done(5800), SSH: active(400, 600)},
		bootView{Kind: restore, ETA: ms(6800), VM: done(5800), SSH: done(600), Ready: true, Total: ms(6400)},
		bootView{Kind: restore, ETA: ms(6800), VM: done(5800), SSH: done(600), Ready: true, Total: ms(6400)}, // drawn once
	)
	check(t, got, "devbox is asleep — waking it up (about 7s)\r\n\r\n"+
		"  "+dot+" VM           0.0s"+muted+" · about 6s"+normal+el+
		"\r  "+dot+" VM           2.1s"+muted+" · about 4s"+normal+el+
		"\r  "+ok+" VM           restored in 5.8s"+el+"\r\n"+
		"  "+dot+" SSH          0.0s"+muted+" · about 1s"+normal+el+
		"\r  "+dot+" SSH          0.4s"+muted+" · about 1s"+normal+el+
		"\r  "+ok+" SSH          answers after 0.6s"+el+"\r\n"+
		"    Repos        "+muted+"sync continues in the background"+normal+"\r\n\r\n"+
		"  Ready in 6s (memory restored 6s).\r\n\r\n")
}

func TestTheTranscriptOfAColdBoot(t *testing.T) {
	cold := WakeCold
	got := transcript(xterm,
		bootView{Kind: cold, ETA: ms(22000), VM: active(100, 20900)},
		bootView{Kind: cold, ETA: ms(22000), VM: done(18200), SSH: active(3000, 0)},
		bootView{Kind: cold, ETA: ms(22000), VM: done(18200), SSH: done(3500), Ready: true, Total: ms(21700)},
	)
	check(t, got, "devbox is off — starting it (about 22s)\r\n\r\n"+
		"  "+dot+" VM           0.1s"+muted+" · about 21s"+normal+el+
		"\r  "+ok+" VM           started in 18.2s"+el+"\r\n"+
		"  "+dot+" SSH          3.0s"+muted+" · a few more seconds"+normal+el+
		"\r  "+ok+" SSH          answers after 3.5s"+el+"\r\n"+
		"    Repos        "+muted+"sync continues in the background"+normal+"\r\n\r\n"+
		"  Ready in 22s (booted 18s).\r\n\r\n")
}

// The wait is one clock from the request, and its parts add up to it: the
// time before the restore began (a sleep still being saved) is said, not left out.
func TestTheReadyLineAddsUpFromTheRequest(t *testing.T) {
	restore := WakeRestore
	got := transcript(xterm,
		bootView{Kind: restore, ETA: ms(34000), VM: done(34000), SSH: done(400), Ready: true, Total: ms(40400), Waited: ms(6000)},
	)
	if !strings.HasSuffix(got, "  Ready in 40s (waiting to start 6s, memory restored 34s).\r\n\r\n") {
		t.Errorf("transcript:\n%q", got)
	}
}

// A wake that was already running when the connection came is shown from where it is.
func TestTheTranscriptOfAWakeThatWasUnderWay(t *testing.T) {
	restore := WakeRestore
	got := transcript(xterm,
		bootView{Kind: restore, Joined: true, ETA: ms(1000), VM: done(0), SSH: active(200, 800)},
		bootView{Kind: restore, Joined: true, ETA: ms(1000), VM: done(0), SSH: done(700), Ready: true, Total: ms(700)},
	)
	check(t, got, "devbox is waking up (about 1s)\r\n\r\n"+
		"  "+ok+" VM           running"+el+"\r\n"+
		"  "+dot+" SSH          0.2s"+muted+" · about 1s"+normal+el+
		"\r  "+ok+" SSH          answers after 0.7s"+el+"\r\n"+
		"    Repos        "+muted+"sync continues in the background"+normal+"\r\n\r\n"+
		"  Ready in 1s (it was running).\r\n\r\n")
}

func TestTheTranscriptOfAFailureAndOfATimeout(t *testing.T) {
	restore := WakeRestore
	screen := &bootScreen{term: xterm}
	failed := screen.draw(bootView{Kind: restore, ETA: ms(6800), VM: active(900, 4900)}) +
		screen.draw(bootView{Kind: restore, ETA: ms(6800), VM: bootPhase{State: phaseFailed, Error: `incus: Failed to start device "eth0"`}}) +
		screen.failure("code.example.com") +
		screen.draw(bootView{Kind: restore, VM: active(2000, 0)}) // nothing is drawn after the end
	check(t, failed, "devbox is asleep — waking it up (about 7s)\r\n\r\n"+
		"  "+dot+" VM           0.9s"+muted+" · about 5s"+normal+el+
		"\r  "+cross+" VM           incus: Failed to start device \"eth0\""+el+"\r\n"+
		"\r\nSee https://code.example.com for details.\r\n")

	screen = &bootScreen{term: xterm}
	timedOut := screen.draw(bootView{Kind: restore, ETA: ms(6800), VM: done(5800), SSH: active(170000, 0)}) +
		screen.draw(bootView{Kind: restore, ETA: ms(6800), VM: done(5800), SSH: bootPhase{State: phaseFailed, Error: "the devbox's SSH server did not answer in 3 minutes"}}) +
		screen.failure("code.example.com")
	check(t, timedOut, "devbox is asleep — waking it up (about 7s)\r\n\r\n"+
		"  "+ok+" VM           restored in 5.8s"+el+"\r\n"+
		"  "+dot+" SSH          170.0s"+muted+" · a few more seconds"+normal+el+
		"\r  "+cross+" SSH          the devbox's SSH server did not answer in 3 minutes"+el+"\r\n"+
		"\r\nSee https://code.example.com for details.\r\n")
	if waited(180*time.Second) != "3 minutes" || waited(time.Minute) != "a minute" || waited(300*time.Millisecond) != "300ms" {
		t.Errorf("timeouts in words: %q, %q, %q", waited(180*time.Second), waited(time.Minute), waited(300*time.Millisecond))
	}
}

// A dumb terminal cannot redraw a line or show colour: each phase is one line, when it is over.
func TestTheTranscriptOnADumbTerminal(t *testing.T) {
	restore := WakeRestore
	dumb := terminalOf("dumb", map[string]string{"LC_ALL": "en_US.UTF-8"})
	got := transcript(dumb,
		bootView{Kind: restore, ETA: ms(6800), VM: active(0, 5800)},
		bootView{Kind: restore, ETA: ms(6800), VM: active(2100, 3700)},
		bootView{Kind: restore, ETA: ms(6800), VM: done(5800), SSH: active(400, 600)},
		bootView{Kind: restore, ETA: ms(6800), VM: done(5800), SSH: done(600), Ready: true, Total: ms(6400)},
	)
	check(t, got, "devbox is asleep — waking it up (about 7s)\r\n\r\n"+
		"  ✓ VM           restored in 5.8s\r\n"+
		"  ✓ SSH          answers after 0.6s\r\n"+
		"    Repositories        sync continues in the background\r\n\r\n"+
		"  Ready in 6s (memory restored 6s).\r\n\r\n")
	if strings.Contains(got, "\x1b") {
		t.Error("an escape sequence on a dumb terminal")
	}
}

// Without a UTF-8 locale the symbols are plain characters.
func TestTheTranscriptWithoutUTF8(t *testing.T) {
	restore := WakeRestore
	ascii := terminalOf("vt100", map[string]string{"LANG": "C"})
	got := transcript(ascii,
		bootView{Kind: restore, ETA: ms(6800), VM: active(2100, 3700)},
		bootView{Kind: restore, ETA: ms(6800), VM: bootPhase{State: phaseFailed, Error: "no room"}},
	)
	check(t, got, "devbox is asleep - waking it up (about 7s)\r\n\r\n"+
		"  \x1b[38;5;75m*\x1b[0m VM           2.1s"+muted+" - about 4s"+normal+el+
		"\r  \x1b[38;5;203m-\x1b[0m VM           no room"+el+"\r\n")
	for _, r := range got {
		if r > 127 {
			t.Errorf("a character outside ASCII: %q", r)
		}
	}
	plus := transcript(ascii, bootView{Kind: restore, ETA: ms(1000), VM: done(1000), SSH: done(100), Ready: true, Total: ms(1100)})
	if !strings.Contains(plus, "\x1b[38;5;114m+\x1b[0m VM           restored in 1.0s") {
		t.Errorf("a finished phase without UTF-8: %q", plus)
	}
}

func TestWhatATerminalCanShowIsReadFromWhatTheClientSent(t *testing.T) {
	for _, c := range []struct {
		term string
		env  map[string]string
		want terminal
	}{
		{"xterm-256color", map[string]string{"LANG": "en_US.UTF-8"}, terminal{Colour: true, Unicode: true, Live: true}},
		{"xterm", map[string]string{"LC_CTYPE": "de_DE.utf8"}, terminal{Colour: true, Unicode: true, Live: true}},
		{"xterm", nil, terminal{Colour: true, Live: true}},
		{"dumb", map[string]string{"LANG": "en_US.UTF-8"}, terminal{Unicode: true}},
		{"", nil, terminal{}},
	} {
		if got := terminalOf(c.term, c.env); got != c.want {
			t.Errorf("terminalOf(%q, %v) = %+v, want %+v", c.term, c.env, got, c.want)
		}
	}
}

// Only a connection from the internet proves the router forwards the port: not the loopback, a
// private or link-local address, or one a provider shares among homes (CGNAT).
func TestOnlyAPublicAddressIsFromTheInternet(t *testing.T) {
	for addr, want := range map[string]bool{
		"203.0.113.7": true, "2001:db8::1": true,
		"127.0.0.1": false, "::1": false, "192.168.1.20": false, "10.0.0.5": false, "172.18.0.1": false,
		"169.254.1.1": false, "fe80::1": false, "100.64.0.1": false, "100.127.255.254": false, "not an address": false,
	} {
		if got := fromInternet(addr); got != want {
			t.Errorf("fromInternet(%q) = %v, want %v", addr, got, want)
		}
	}
}

// A step that took no time to speak of is no line of its own: the SSH server that answered at
// once is in the VM's line, and in the whole.
func TestAStepUnderHalfASecondHasNoLineOfItsOwn(t *testing.T) {
	restore := WakeRestore
	got := transcript(xterm,
		bootView{Kind: restore, ETA: ms(6800), VM: active(0, 5800)},
		bootView{Kind: restore, ETA: ms(6800), VM: done(5800), SSH: done(100), Ready: true, Total: ms(5900)},
	)
	check(t, got, "devbox is asleep — waking it up (about 7s)\r\n\r\n"+
		"  "+dot+" VM           0.0s"+muted+" · about 6s"+normal+el+
		"\r  "+ok+" VM           restored in 5.8s"+el+"\r\n"+
		"    Repos        "+muted+"sync continues in the background"+normal+"\r\n\r\n"+
		"  Ready in 6s (memory restored 6s).\r\n\r\n")
}
