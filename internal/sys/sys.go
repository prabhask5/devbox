// Package sys is the boundary between devbox's Go services and the operating system: the clock
// and the file system. Code takes these interfaces instead of calling the os and time packages,
// so tests run against fakes and never touch the machine they run on.
package sys

import (
	"io/fs"
	"os"
	"path/filepath"
	"syscall"
	"time"
)

// Clock tells the time.
type Clock interface {
	Now() time.Time
}

// FS reads and writes whole files.
type FS interface {
	ReadFile(name string) ([]byte, error)
	// Open reads a file as it goes, for one that is too large to hold.
	Open(name string) (fs.File, error)
	// WriteFile replaces name atomically: readers see the old content or the new, never a part.
	WriteFile(name string, data []byte, perm fs.FileMode) error
	Stat(name string) (fs.FileInfo, error)
}

// SystemClock is the real clock.
func SystemClock() Clock { return systemClock{} }

type systemClock struct{}

func (systemClock) Now() time.Time { return time.Now() }

// OS is the real file system.
func OS() FS { return osFS{} }

type osFS struct{}

func (osFS) ReadFile(name string) ([]byte, error) {
	return os.ReadFile(name) //nolint:gosec // reading the file the caller names is this type's job
}

func (osFS) Open(name string) (fs.File, error) {
	return os.Open(name) //nolint:gosec // as above
}

func (osFS) Stat(name string) (fs.FileInfo, error) { return os.Stat(name) }

func (osFS) WriteFile(name string, data []byte, perm fs.FileMode) error {
	if err := os.MkdirAll(filepath.Dir(name), 0o755); err != nil { //nolint:gosec // state directories hold nothing secret; files get the mode asked for
		return err
	}
	tmp, err := os.CreateTemp(filepath.Dir(name), filepath.Base(name)+".*")
	if err != nil {
		return err
	}
	defer os.Remove(tmp.Name()) //nolint:errcheck // already renamed on success
	if _, err := tmp.Write(data); err != nil {
		tmp.Close() //nolint:errcheck,gosec // the write error is the one to report
		return err
	}
	if err := tmp.Chmod(perm); err != nil {
		tmp.Close() //nolint:errcheck,gosec // the chmod error is the one to report
		return err
	}
	if err := tmp.Close(); err != nil {
		return err
	}
	return os.Rename(tmp.Name(), name)
}

// Disks looks at the file systems of the host, for what Incus does not say about a storage
// pool. Nothing here writes.
type Disks interface {
	// ReadFile reads a small file of /proc or /sys.
	ReadFile(name string) ([]byte, error)
	// ReadDir lists the names in a directory.
	ReadDir(name string) ([]string, error)
	// Free returns the bytes free in the file system that holds path, as root may use them.
	Free(path string) (uint64, error)
	// File returns the size of the file at path and how much of it is written to disk; a
	// sparse file has less on disk than its size.
	File(path string) (size, onDisk uint64, err error)
}

// OSDisks is the real host.
func OSDisks() Disks { return osDisks{} }

type osDisks struct{}

func (osDisks) ReadFile(name string) ([]byte, error) {
	return os.ReadFile(name) //nolint:gosec // reading the file the caller names is this type's job
}

func (osDisks) ReadDir(name string) ([]string, error) {
	entries, err := os.ReadDir(name)
	names := make([]string, 0, len(entries))
	for _, entry := range entries {
		names = append(names, entry.Name())
	}
	return names, err
}

func (osDisks) Free(path string) (uint64, error) {
	var st syscall.Statfs_t
	if err := syscall.Statfs(path, &st); err != nil {
		return 0, err
	}
	return st.Bfree * uint64(st.Bsize), nil //nolint:gosec // a block size is positive; its type differs by platform
}

func (osDisks) File(path string) (size, onDisk uint64, err error) {
	info, err := os.Stat(path)
	if err != nil {
		return 0, 0, err
	}
	st, ok := info.Sys().(*syscall.Stat_t)
	if !ok || !info.Mode().IsRegular() {
		return 0, 0, fs.ErrInvalid
	}
	return uint64(info.Size()), uint64(st.Blocks) * 512, nil //nolint:gosec // sizes are not negative
}
