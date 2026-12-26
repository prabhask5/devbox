package scripts_test

import (
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"

	"github.com/prabhask5/devbox/tests/go/repo"
)

// A release as install.sh sees it: the two builds of the CLI and of the gateway (scripts that say
// who they are) and SHA256SUMS. tamper changes a build after its checksum was written. It also answers as GitHub's
// releases page does: /latest redirects to the newest release's tag, and to the list when there
// is none (/none/latest); under /ssh the newest is a release of the SSH client alone.
func fakeRelease(t *testing.T, tamper bool) *httptest.Server {
	t.Helper()
	files := map[string]string{}
	var sums strings.Builder
	for _, arch := range []string{"amd64", "arm64"} {
		for _, program := range []string{"devbox", "devbox-gateway"} {
			name := program + "-linux-" + arch
			files[name] = "#!/bin/sh\necho \"" + program + " 1.2.3 (" + arch + ")\"\n"
			sum := sha256.Sum256([]byte(files[name]))
			fmt.Fprintf(&sums, "%s  %s\n", hex.EncodeToString(sum[:]), name)
			if tamper && program == "devbox-gateway" {
				files[name] += "echo tampered\n"
			}
		}
	}
	files["SHA256SUMS"] = sums.String() + "0000  devbox-vm-linux-amd64.tar.gz\n"
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/latest":
			http.Redirect(w, r, "/tag/v1.2.3", http.StatusFound)
			return
		case "/none/latest":
			http.Redirect(w, r, "/none", http.StatusFound)
			return
		case "/ssh/latest":
			http.Redirect(w, r, "/ssh/tag/ssh-v0.1.0", http.StatusFound)
			return
		case "/tag/v1.2.3", "/none", "/ssh/tag/ssh-v0.1.0":
			return
		}
		content, found := files[strings.TrimPrefix(strings.TrimPrefix(r.URL.Path, "/download"), "/v1.2.3/")]
		if !found {
			http.NotFound(w, r)
			return
		}
		_, _ = w.Write([]byte(content))
	}))
	t.Cleanup(server.Close)
	return server
}

// install runs install.sh under a shell on a machine that says it is the given system, and
// returns its exit code, what it printed and the directory the command is linked from. The
// releases go into lib, which is that directory's sibling.
func install(t *testing.T, shell, system, machine string, env ...string) (int, string, string) {
	t.Helper()
	root, tools := t.TempDir(), t.TempDir()
	dir := filepath.Join(root, "bin")
	if err := os.Mkdir(dir, 0o755); err != nil {
		t.Fatal(err)
	}
	uname := fmt.Sprintf("#!/bin/sh\ncase $1 in -s) echo %s ;; -m) echo %s ;; esac\n", system, machine)
	if err := os.WriteFile(filepath.Join(tools, "uname"), []byte(uname), 0o755); err != nil {
		t.Fatal(err)
	}
	cmd := exec.Command(shell, filepath.Join(repo.Root(t), "install.sh"))
	cmd.Env = append([]string{"PATH=" + tools + string(os.PathListSeparator) + os.Getenv("PATH"), "HOME=" + t.TempDir(), "DEVBOX_INSTALL_DIR=" + dir, "DEVBOX_LIB_DIR=" + filepath.Join(root, "lib")}, env...)
	out, _ := cmd.CombinedOutput()
	return cmd.ProcessState.ExitCode(), string(out), dir
}

func shells(t *testing.T) []string {
	t.Helper()
	var found []string
	for _, shell := range []string{"sh", "dash", "bash"} {
		if _, err := exec.LookPath(shell); err == nil {
			found = append(found, shell)
		}
	}
	return found
}

func TestInstallScriptInstallsTheBuildForTheMachineAfterCheckingIt(t *testing.T) {
	release := fakeRelease(t, false)
	for _, shell := range shells(t) {
		for machine, arch := range map[string]string{"x86_64": "amd64", "aarch64": "arm64", "arm64": "arm64"} {
			code, out, dir := install(t, shell, "Linux", machine, "DEVBOX_VERSION=v1.2.3", "DEVBOX_BASE_URL="+release.URL+"/v1.2.3")
			lib := filepath.Join(filepath.Dir(dir), "lib")
			for _, program := range []string{"devbox", "devbox-gateway"} {
				info, err := os.Stat(filepath.Join(lib, "releases/v1.2.3", program))
				if code != 0 || err != nil || info.Mode().Perm() != 0o755 {
					t.Fatalf("%s on %s, %s: exit %d, %v\n%s", shell, machine, program, code, err, out)
				}
			}
			if target, _ := os.Readlink(filepath.Join(lib, "current")); target != "releases/v1.2.3" {
				t.Errorf("%s on %s: current is %q", shell, machine, target)
			}
			if target, _ := os.Readlink(filepath.Join(dir, "devbox")); target != filepath.Join(lib, "current/devbox") {
				t.Errorf("%s on %s: the command links to %q", shell, machine, target)
			}
			want := "Downloading devbox v1.2.3 (" + arch + ")…\nInstalled " + filepath.Join(lib, "releases/v1.2.3") + " (devbox 1.2.3 (" + arch + ")); " + filepath.Join(dir, "devbox") + " runs it.\nNext: run `devbox up`. It asks for what it needs and sets everything up.\n"
			if out != want {
				t.Errorf("%s on %s printed:\n%s", shell, machine, out)
			}
			if entries, _ := os.ReadDir(dir); len(entries) != 1 {
				t.Errorf("%s left %d files in the install directory", shell, len(entries))
			}
			if entries, _ := os.ReadDir(filepath.Join(lib, "releases")); len(entries) != 1 {
				t.Errorf("%s left %d entries in releases", shell, len(entries))
			}
		}
	}
}

func TestInstallScriptWithNoVersionInstallsTheLatestRelease(t *testing.T) {
	release := fakeRelease(t, false)
	for _, shell := range shells(t) {
		code, out, dir := install(t, shell, "Linux", "x86_64", "DEVBOX_RELEASES_URL="+release.URL)
		lib := filepath.Join(filepath.Dir(dir), "lib")
		want := "Downloading devbox v1.2.3 (amd64)…\nInstalled " + filepath.Join(lib, "releases/v1.2.3") + " (devbox 1.2.3 (amd64)); " + filepath.Join(dir, "devbox") + " runs it.\nNext: run `devbox up`. It asks for what it needs and sets everything up.\n"
		if code != 0 || out != want {
			t.Errorf("%s: exit %d\n%s", shell, code, out)
		}
	}
}

func TestInstallScriptRefusesWhatItCannotInstallAndInstallsNothing(t *testing.T) {
	release, tampered := fakeRelease(t, false), fakeRelease(t, true)
	at := func(server *httptest.Server) []string {
		return []string{"DEVBOX_VERSION=v1.2.3", "DEVBOX_BASE_URL=" + server.URL + "/v1.2.3"}
	}
	for _, shell := range shells(t) {
		for name, c := range map[string]struct {
			system, machine string
			env             []string
			want            string
		}{
			"a download that is not what was released": {"Linux", "x86_64", at(tampered), "install.sh: the download does not match its checksum (expected "},
			"a release that does not exist":            {"Linux", "x86_64", []string{"DEVBOX_VERSION=v9.9.9", "DEVBOX_BASE_URL=" + release.URL + "/v9.9.9"}, "install.sh: could not download " + release.URL + "/v9.9.9/SHA256SUMS\n"},
			"no release yet":                           {"Linux", "x86_64", []string{"DEVBOX_RELEASES_URL=" + release.URL + "/none"}, "install.sh: there is no release yet. Set DEVBOX_VERSION to a tag, such as a release candidate.\n"},
			"only an SSH client release":               {"Linux", "x86_64", []string{"DEVBOX_RELEASES_URL=" + release.URL + "/ssh"}, "install.sh: there is no release yet. Set DEVBOX_VERSION to a tag, such as a release candidate.\n"},
			"releases that cannot be reached":          {"Linux", "x86_64", []string{"DEVBOX_RELEASES_URL=http://127.0.0.1:1"}, "install.sh: could not find the latest release at http://127.0.0.1:1/latest. Set DEVBOX_VERSION to a tag such as v1.0.0.\n"},
			"a Mac":                                    {"Darwin", "arm64", at(release), "install.sh: devbox runs on a Linux server (this is Darwin). On your own computer you only need the SSH client: DevRex, your devbox's page, gives you the line to paste, in Settings, Computers.\n"},
			"a machine there is no build for":          {"Linux", "riscv64", at(release), "install.sh: there is no build for riscv64: amd64 and arm64 are built.\n"},
		} {
			code, out, dir := install(t, shell, c.system, c.machine, c.env...)
			// (curl says its own piece about a missing file before the script does.)
			if code != 1 || !strings.Contains(out, c.want) {
				t.Errorf("%s, %s: exit %d\n%s", shell, name, code, out)
			}
			if entries, _ := os.ReadDir(dir); len(entries) != 0 {
				t.Errorf("%s, %s: %d files were installed", shell, name, len(entries))
			}
			if entries, _ := os.ReadDir(filepath.Join(filepath.Dir(dir), "lib/releases")); len(entries) != 0 {
				t.Errorf("%s, %s: %d releases were installed", shell, name, len(entries))
			}
		}
		// A directory that cannot be written to is said before anything is downloaded.
		code, out, _ := install(t, shell, "Linux", "x86_64", append(at(release), "DEVBOX_INSTALL_DIR=/no/such/directory")...)
		if code != 1 || out != "install.sh: /no/such/directory cannot be written to: run this with sudo, or set DEVBOX_INSTALL_DIR.\n" {
			t.Errorf("%s, no directory: exit %d\n%s", shell, code, out)
		}
	}
}

// A second release goes next to the first and becomes current; the first is kept for
// `devbox update` to go back to.
func TestInstallScriptKeepsTheReleaseBeforeIt(t *testing.T) {
	release := fakeRelease(t, false)
	root, tools := t.TempDir(), t.TempDir()
	uname := "#!/bin/sh\ncase $1 in -s) echo Linux ;; -m) echo x86_64 ;; esac\n"
	if err := os.WriteFile(filepath.Join(tools, "uname"), []byte(uname), 0o755); err != nil {
		t.Fatal(err)
	}
	lib, dir := filepath.Join(root, "lib"), filepath.Join(root, "bin")
	if err := os.MkdirAll(filepath.Join(lib, "releases/v1.2.2"), 0o755); err != nil {
		t.Fatal(err)
	}
	_ = os.Mkdir(dir, 0o755)
	_ = os.Symlink("releases/v1.2.2", filepath.Join(lib, "current"))
	cmd := exec.Command("sh", filepath.Join(repo.Root(t), "install.sh"))
	cmd.Env = []string{"PATH=" + tools + string(os.PathListSeparator) + os.Getenv("PATH"), "HOME=" + t.TempDir(), "DEVBOX_INSTALL_DIR=" + dir, "DEVBOX_LIB_DIR=" + lib, "DEVBOX_VERSION=v1.2.3", "DEVBOX_BASE_URL=" + release.URL + "/v1.2.3"}
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("%v\n%s", err, out)
	}
	entries, _ := os.ReadDir(filepath.Join(lib, "releases"))
	if len(entries) != 2 || entries[0].Name() != "v1.2.2" || entries[1].Name() != "v1.2.3" {
		t.Errorf("releases: %v", entries)
	}
	if target, _ := os.Readlink(filepath.Join(lib, "current")); target != "releases/v1.2.3" {
		t.Errorf("current is %q", target)
	}
	if _, err := os.Lstat(filepath.Join(lib, ".current.new")); err == nil {
		t.Error("the new link was left behind")
	}
}
