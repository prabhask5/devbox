package sys

import (
	"bytes"
	"io/fs"
	"slices"
	"strings"
	"sync"
	"time"
)

// FakeClock is a [Clock] that moves only when told to.
type FakeClock struct {
	mu  sync.Mutex
	now time.Time
}

// NewFakeClock returns a clock stopped at now.
func NewFakeClock(now time.Time) *FakeClock { return &FakeClock{now: now} }

// Now implements [Clock].
func (c *FakeClock) Now() time.Time {
	c.mu.Lock()
	defer c.mu.Unlock()
	return c.now
}

// Advance moves the clock forward by d.
func (c *FakeClock) Advance(d time.Duration) {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.now = c.now.Add(d)
}

// MemFS is an [FS] held in memory.
type MemFS struct {
	mu    sync.Mutex
	files map[string]memFile
}

type memFile struct {
	data []byte
	perm fs.FileMode
	mod  time.Time
}

// NewMemFS returns an empty file system.
func NewMemFS() *MemFS { return &MemFS{files: map[string]memFile{}} }

// ReadFile implements [FS].
func (m *MemFS) ReadFile(name string) ([]byte, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	f, ok := m.files[name]
	if !ok {
		return nil, &fs.PathError{Op: "open", Path: name, Err: fs.ErrNotExist}
	}
	return append([]byte(nil), f.data...), nil
}

// Open implements [FS].
func (m *MemFS) Open(name string) (fs.File, error) {
	info, err := m.Stat(name)
	if err != nil {
		return nil, err
	}
	data, err := m.ReadFile(name)
	if err != nil {
		return nil, err
	}
	return &memOpen{bytes.NewReader(data), info}, nil
}

type memOpen struct {
	*bytes.Reader
	info fs.FileInfo
}

func (m *memOpen) Stat() (fs.FileInfo, error) { return m.info, nil }
func (m *memOpen) Close() error               { return nil }

// WriteFile implements [FS].
func (m *MemFS) WriteFile(name string, data []byte, perm fs.FileMode) error {
	m.mu.Lock()
	defer m.mu.Unlock()
	m.files[name] = memFile{append([]byte(nil), data...), perm, time.Now()}
	return nil
}

// Remove deletes name; removing a file that does not exist is not an error.
func (m *MemFS) Remove(name string) {
	m.mu.Lock()
	defer m.mu.Unlock()
	delete(m.files, name)
}

// Stat implements [FS].
func (m *MemFS) Stat(name string) (fs.FileInfo, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	f, ok := m.files[name]
	if !ok {
		return nil, &fs.PathError{Op: "stat", Path: name, Err: fs.ErrNotExist}
	}
	return memInfo{name, f}, nil
}

type memInfo struct {
	name string
	file memFile
}

func (i memInfo) Name() string       { return i.name }
func (i memInfo) Size() int64        { return int64(len(i.file.data)) }
func (i memInfo) Mode() fs.FileMode  { return i.file.perm }
func (i memInfo) ModTime() time.Time { return i.file.mod }
func (i memInfo) IsDir() bool        { return false }
func (i memInfo) Sys() any           { return nil }

// FakeDisks is a [Disks] that holds what a test puts into it. A path that was not put there
// does not exist.
type FakeDisks struct {
	mu    sync.Mutex
	files map[string]string
	free  map[string]uint64
	sizes map[string][2]uint64
}

// NewFakeDisks returns a host with nothing on it.
func NewFakeDisks() *FakeDisks {
	return &FakeDisks{files: map[string]string{}, free: map[string]uint64{}, sizes: map[string][2]uint64{}}
}

// SetFile puts a file of /proc or /sys there.
func (d *FakeDisks) SetFile(name, content string) {
	d.mu.Lock()
	defer d.mu.Unlock()
	d.files[name] = content
}

// SetFree says how much is free in the file system that holds exactly path.
func (d *FakeDisks) SetFree(path string, free uint64) {
	d.mu.Lock()
	defer d.mu.Unlock()
	d.free[path] = free
}

// SetSize puts a file with a size there, of which onDisk bytes are written out.
func (d *FakeDisks) SetSize(path string, size, onDisk uint64) {
	d.mu.Lock()
	defer d.mu.Unlock()
	d.sizes[path] = [2]uint64{size, onDisk}
}

// ReadFile implements [Disks].
func (d *FakeDisks) ReadFile(name string) ([]byte, error) {
	d.mu.Lock()
	defer d.mu.Unlock()
	content, ok := d.files[name]
	if !ok {
		return nil, &fs.PathError{Op: "open", Path: name, Err: fs.ErrNotExist}
	}
	return []byte(content), nil
}

// ReadDir implements [Disks]: the next path segment of every file put below name.
func (d *FakeDisks) ReadDir(name string) ([]string, error) {
	d.mu.Lock()
	defer d.mu.Unlock()
	seen := map[string]bool{}
	names := []string{}
	for file := range d.files {
		rest, ok := strings.CutPrefix(file, strings.TrimSuffix(name, "/")+"/")
		if first, _, _ := strings.Cut(rest, "/"); ok && !seen[first] {
			seen[first] = true
			names = append(names, first)
		}
	}
	if len(names) == 0 {
		return nil, &fs.PathError{Op: "open", Path: name, Err: fs.ErrNotExist}
	}
	slices.Sort(names)
	return names, nil
}

// Free implements [Disks].
func (d *FakeDisks) Free(path string) (uint64, error) {
	d.mu.Lock()
	defer d.mu.Unlock()
	free, ok := d.free[path]
	if !ok {
		return 0, &fs.PathError{Op: "statfs", Path: path, Err: fs.ErrPermission}
	}
	return free, nil
}

// File implements [Disks].
func (d *FakeDisks) File(path string) (size, onDisk uint64, err error) {
	d.mu.Lock()
	defer d.mu.Unlock()
	sizes, ok := d.sizes[path]
	if !ok {
		return 0, 0, &fs.PathError{Op: "stat", Path: path, Err: fs.ErrPermission}
	}
	return sizes[0], sizes[1], nil
}
