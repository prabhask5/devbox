// Command cli measures the budgets of the `devbox` command itself
// and appends the results to the file tests/perf/run.sh prints: how long `devbox --version`
// takes — what every shell prompt hook or script pays for asking — and how long `devbox status`
// takes on a host that is set up, with a fake Incus and stand-ins for `docker` and `curl`.
package main

import (
	"bytes"
	"flag"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strconv"
	"time"

	incusfake "github.com/prabhask5/devbox/tests/fakes/incus"
)

func main() {
	out := flag.String("out", "target/budgets/measured.toml", "file to append `metric = value` lines to")
	binary := flag.String("devbox", "", "path of a devbox binary")
	flag.Parse()
	if err := measure(*out, *binary); err != nil {
		fmt.Fprintln(os.Stderr, "perf:", err)
		os.Exit(1)
	}
}

// median runs a command a number of times, after two runs that warm the caches, and returns
// the median wall time in milliseconds. want must be in what the command prints.
func median(runs int, env []string, want string, binary string, args ...string) (float64, error) {
	times := make([]time.Duration, 0, runs)
	for i := range runs + 2 {
		cmd := exec.Command(binary, args...)
		cmd.Env = env
		var stdout, stderr bytes.Buffer
		cmd.Stdout, cmd.Stderr = &stdout, &stderr
		began := time.Now()
		err := cmd.Run()
		took := time.Since(began)
		if err != nil || !bytes.Contains(stdout.Bytes(), []byte(want)) {
			return 0, fmt.Errorf("devbox %v: %w\n%s%s", args, err, stdout.String(), stderr.String())
		}
		if i >= 2 {
			times = append(times, took)
		}
	}
	slices.Sort(times)
	return float64(times[len(times)/2]) / float64(time.Millisecond), nil
}

func measure(out, binary string) error {
	binary, err := filepath.Abs(binary)
	if err != nil {
		return err
	}
	dir, err := os.MkdirTemp("", "dbx-perf-cli-")
	if err != nil {
		return err
	}
	defer os.RemoveAll(dir)
	etc, bin := filepath.Join(dir, "etc"), filepath.Join(dir, "bin")
	for _, path := range []string{etc, bin, filepath.Join(dir, "state")} {
		if err := os.MkdirAll(path, 0o755); err != nil {
			return err
		}
	}
	config, err := os.ReadFile("tests/fixtures/setup/devbox.toml")
	if err != nil {
		return err
	}
	if err := os.WriteFile(filepath.Join(etc, "devbox.toml"), config, 0o644); err != nil {
		return err
	}
	// What the host answers: the gateway's container runs, and its health and status are fine.
	programs := map[string]string{
		"docker": "#!/bin/sh\necho running\n",
		"curl": "#!/bin/sh\ncase \"$*\" in\n" +
			"  *__devbox/health*) echo '{\"v\": 1, \"status\": \"ok\", \"problems\": []}' ;;\n" +
			"  *) echo '{\"v\": 1, \"version\": \"perf\", \"phase\": \"ready\"}' ;;\nesac\n",
	}
	for name, script := range programs {
		if err := os.WriteFile(filepath.Join(bin, name), []byte(script), 0o755); err != nil {
			return err
		}
	}
	incus, err := incusfake.Start(filepath.Join(dir, "incus.sock"))
	if err != nil {
		return err
	}
	defer incus.Close()
	incus.SetInstance("devbox", "Running", false)
	env := append(os.Environ(),
		"PATH="+bin+string(os.PathListSeparator)+os.Getenv("PATH"),
		"DEVBOX_CONFIG_DIR="+etc, "DEVBOX_HOST_STATE_DIR="+filepath.Join(dir, "state"), "DEVBOX_INCUS_SOCKET="+incus.Socket())

	version, err := median(21, env, "devbox ", binary, "--version")
	if err != nil {
		return err
	}
	status, err := median(9, env, "running", binary, "status")
	if err != nil {
		return err
	}
	// `devbox busy` on a VM with 400 processes and 12 terminals, one of them running an agent:
	// what the gateway pays every minute while the VM is up.
	proc := filepath.Join(dir, "proc")
	if err := fakeProc(proc); err != nil {
		return err
	}
	// The VM has no config of a server's: `busy` is one of the devbox's own commands.
	busyEnv := append(slices.Clone(env), "DEVBOX_PROC="+proc, "HOME="+dir, "DEVBOX_CONFIG_DIR="+filepath.Join(dir, "none"))
	busy, err := median(21, busyEnv, `"busy":true`, binary, "busy", "--json")
	if err != nil {
		return err
	}
	if err := os.MkdirAll(filepath.Dir(out), 0o755); err != nil {
		return err
	}
	file, err := os.OpenFile(out, os.O_APPEND|os.O_CREATE|os.O_WRONLY, 0o644)
	if err != nil {
		return err
	}
	defer file.Close()
	for _, line := range []string{
		"devbox_busy_ms = " + strconv.FormatFloat(busy, 'f', 3, 64),
		"devbox_status_ms = " + strconv.FormatFloat(status, 'f', 3, 64),
		"devbox_version_ms = " + strconv.FormatFloat(version, 'f', 3, 64),
	} {
		fmt.Println(line)
		if _, err := file.WriteString(line + "\n"); err != nil {
			return err
		}
	}
	return file.Close()
}

// fakeProc writes a /proc of 400 processes: services without a terminal, and 12 Rex terminals
// with a shell in front, except one with an agent that started 50 of them.
func fakeProc(proc string) error {
	write := func(path, text string) error {
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			return err
		}
		return os.WriteFile(path, []byte(text), 0o644)
	}
	for name, text := range map[string]string{
		"uptime":  "3600.00 7000.00\n",
		"loadavg": "0.10 0.10 0.10 1/400 9999\n",
		"cpuinfo": "processor\t: 0\nprocessor\t: 1\nprocessor\t: 2\n",
	} {
		if err := write(filepath.Join(proc, name), text); err != nil {
			return err
		}
	}
	for pid := 1; pid <= 400; pid++ {
		comm, tty, tpgid := "worker", 0, -1
		if pid > 300 && pid <= 312 {
			comm, tty, tpgid = "bash", 136<<8|(pid-300), pid
		}
		if pid == 312 {
			comm = "claude"
		}
		parent, cgroup := 1, "/system.slice/worker.service"
		if pid > 300 && pid <= 312 {
			cgroup = fmt.Sprintf("/user.slice/user-1000.slice/user@1000.service/app.slice/rex.service/terminal-%d", pid)
		}
		if pid > 350 {
			parent, cgroup = 312, "/user.slice/user-1000.slice/user@1000.service/app.slice/rex.service/terminal-312"
		}
		for name, text := range map[string]string{"cgroup": "0::" + cgroup + "\n", "cmdline": comm + "\x00", "oom_score_adj": "500\n"} {
			if err := write(filepath.Join(proc, strconv.Itoa(pid), name), text); err != nil {
				return err
			}
		}
		stat := fmt.Sprintf("%d (%s) S %d %d %d %d %d 4194560 100 0 0 0 1 2 0 0 20 0 1 0 100 1000 100\n", pid, comm, parent, pid, pid, tty, tpgid)
		if err := write(filepath.Join(proc, strconv.Itoa(pid), "stat"), stat); err != nil {
			return err
		}
	}
	return nil
}
