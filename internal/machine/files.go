package machine

import (
	"archive/tar"
	"context"
	"errors"
	"fmt"
	"hash/fnv"
	"io"
	"io/fs"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"time"
)

// Stamp is what tells whether a file changed.
type Stamp struct {
	Size  int64       `json:"size"`
	Mtime int64       `json:"mtime"` // ns; a file that was sent has the one it had where it came from
	Mode  fs.FileMode `json:"mode"`
}

// Files are the ones of a repository that git has or would add: what it ignores stays where it is, so
// that secrets and build products do not travel.
func Files(ctx context.Context, dir string) (map[string]Stamp, error) {
	cmd := exec.CommandContext(ctx, "git", "ls-files", "-z", "--cached", "--others", "--exclude-standard")
	cmd.Dir = dir
	out, err := cmd.Output()
	if err != nil {
		var exit *exec.ExitError
		if errors.As(err, &exit) {
			return nil, fmt.Errorf("git: %s", strings.TrimSpace(string(exit.Stderr)))
		}
		return nil, err
	}
	all := map[string]Stamp{}
	for name := range strings.SplitSeq(string(out), "\x00") {
		if name == "" {
			continue
		}
		info, err := os.Lstat(filepath.Join(dir, name))
		if err != nil || info.IsDir() {
			continue // deleted and not committed yet, or a repository inside this one
		}
		all[name] = stampOf(filepath.Join(dir, name), info)
	}
	return all, nil
}

func stampOf(path string, info fs.FileInfo) Stamp {
	s := Stamp{Size: info.Size(), Mtime: info.ModTime().UnixNano(), Mode: info.Mode() & (fs.ModePerm | fs.ModeSymlink)}
	if info.Mode()&fs.ModeSymlink != 0 {
		// A link's own time does not travel: where it leads says whether it is the same.
		to, _ := os.Readlink(path)
		h := fnv.New64a()
		_, _ = h.Write([]byte(to))
		s.Mode, s.Mtime = fs.ModeSymlink, int64(h.Sum64()>>1)
	}
	return s
}

// pack writes files as a tar.
func pack(w io.Writer, dir string, names []string) error {
	t := tar.NewWriter(w)
	for _, name := range names {
		path := filepath.Join(dir, name)
		info, err := os.Lstat(path)
		if errors.Is(err, fs.ErrNotExist) {
			continue // gone since it was listed: the next time says so
		}
		if err != nil {
			return err
		}
		if err := packOne(t, path, name, info); err != nil {
			return err
		}
	}
	return t.Close()
}

func packOne(t *tar.Writer, path, name string, info fs.FileInfo) error {
	h := &tar.Header{Name: name, Mode: int64(info.Mode().Perm()), ModTime: info.ModTime(), Format: tar.FormatPAX}
	switch {
	case info.Mode()&fs.ModeSymlink != 0:
		to, err := os.Readlink(path)
		if err != nil {
			return err
		}
		h.Typeflag, h.Linkname = tar.TypeSymlink, to
		return t.WriteHeader(h)
	case !info.Mode().IsRegular():
		return nil
	}
	f, err := os.Open(path) //nolint:gosec // a file of the repository
	if err != nil {
		return err
	}
	defer f.Close() //nolint:errcheck // read only
	h.Typeflag, h.Size = tar.TypeReg, info.Size()
	if err := t.WriteHeader(h); err != nil {
		return err
	}
	// One that grows meanwhile is sent as long as it was; one that shrinks is filled up.
	n, err := io.Copy(t, io.LimitReader(f, h.Size))
	if err != nil {
		return err
	}
	_, err = io.CopyN(t, zeros{}, h.Size-n)
	return err
}

type zeros struct{}

func (zeros) Read(p []byte) (int, error) {
	clear(p)
	return len(p), nil
}

// unpack writes the files of a tar into dir. may says whether one may be written; nil is always.
func unpack(r io.Reader, dir string, may func(name string) bool) (written []string, err error) {
	root, err := os.OpenRoot(dir) // no name and no link in it leads out of there
	if err != nil {
		return nil, err
	}
	defer root.Close() //nolint:errcheck // nothing is pending on it
	t := tar.NewReader(r)
	for {
		h, err := t.Next()
		if errors.Is(err, io.EOF) {
			return written, nil
		}
		if err != nil {
			return written, err
		}
		if may != nil && !may(h.Name) {
			continue
		}
		if err := unpackOne(t, root, h); err != nil {
			return written, err
		}
		written = append(written, h.Name)
	}
}

func unpackOne(t *tar.Reader, root *os.Root, h *tar.Header) error {
	if parent := filepath.Dir(h.Name); parent != "." {
		if err := root.MkdirAll(parent, 0o755); err != nil {
			return err
		}
	}
	if err := root.Remove(h.Name); err != nil && !errors.Is(err, fs.ErrNotExist) {
		return err
	}
	switch h.Typeflag {
	case tar.TypeSymlink:
		return root.Symlink(h.Linkname, h.Name)
	case tar.TypeReg:
	default:
		return nil
	}
	f, err := root.OpenFile(h.Name, os.O_CREATE|os.O_WRONLY|os.O_TRUNC, fs.FileMode(h.Mode)&fs.ModePerm) //nolint:gosec // the bits of a file's rights
	if err != nil {
		return err
	}
	if _, err := io.Copy(f, t); err != nil {
		_ = f.Close()
		return err
	}
	if err := f.Chmod(fs.FileMode(h.Mode) & fs.ModePerm); err != nil { //nolint:gosec // as above
		_ = f.Close()
		return err
	}
	if err := f.Close(); err != nil {
		return err
	}
	return root.Chtimes(h.Name, time.Time{}, h.ModTime)
}
