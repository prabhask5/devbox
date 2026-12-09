// Package pool works out how full the storage pool under the VM is, from what Incus says of it
// and, where that is not enough, from what the file system says itself. It only computes: the
// gateway gathers the numbers. devbox_core::pool in the CLI is the same in Rust, and both run
// the cases in tests/fixtures/pool.
package pool

// Known says how far Free can be trusted.
type Known string

// How well the free space is known.
const (
	Yes    Known = "yes"     // Free is what can still be written
	AtMost Known = "at-most" // no more than Free can be written, and maybe less (btrfs, without its own count)
	No     Known = "no"      // nothing is known: Incus gave no size
)

// What holds Free below the pool's own count.
const (
	CapMetadata = "metadata" // btrfs has no room left for metadata: nothing can be written
	CapFile     = "file"     // the pool is a file, and the disk under it has less room
)

// The sizes the limits are made of.
const (
	GiB = 1 << 30
	// BuildMost is the most kept free for a day of work (see Build).
	BuildMost = 10 * GiB
	// MetadataFloor is the metadata btrfs must still have room for, beyond its global reserve,
	// before the pool counts as full: one of its small metadata chunks. With less, and nothing
	// unallocated to make a new chunk from, writes fail whatever is free for data.
	MetadataFloor = 256 << 20
)

// Btrfs is the file system's own count, from /sys/fs/btrfs/<uuid>/allocation: per kind of
// chunk, the bytes it can hold, the bytes in use, and the bytes of the device it takes (twice
// the first for DUP).
type Btrfs struct {
	DataTotal  uint64 `json:"data_total"`
	DataUsed   uint64 `json:"data_used"`
	DataDisk   uint64 `json:"data_disk"`
	MetaTotal  uint64 `json:"meta_total"`
	MetaUsed   uint64 `json:"meta_used"`
	MetaDisk   uint64 `json:"meta_disk"`
	SystemDisk uint64 `json:"system_disk"`
	Reserve    uint64 `json:"reserve"` // global_rsv_size, metadata set aside for btrfs itself
}

// File is the disk under a pool that is a file.
type File struct {
	HostFree uint64 `json:"host_free"` // free in the file system that holds the file
	Size     uint64 `json:"size"`      // the file's size; 0 when the file cannot be looked at
	OnDisk   uint64 `json:"on_disk"`   // how much of it is written out already
}

// Input is everything the measure is made from.
type Input struct {
	Driver string `json:"driver"`
	Total  uint64 `json:"total"` // from Incus; 0 when it does not say
	Used   uint64 `json:"used"`
	Btrfs  *Btrfs `json:"btrfs"`
	File   *File  `json:"file"`
}

// Space is how full a pool is.
type Space struct {
	Total uint64
	Used  uint64 // as Incus counts it
	Free  uint64 // what can still be written, as far as Known says
	Known Known
	Cap   string // "", CapMetadata or CapFile
}

func minus(a, b uint64) uint64 {
	if b > a {
		return 0
	}
	return a - b
}

// copies is how many bytes of the device one byte in a chunk takes: 1 for single, 2 for DUP
// and RAID1.
func copies(disk, total, otherwise uint64) uint64 {
	if total == 0 {
		return otherwise
	}
	return max(1, (disk+total/2)/total)
}

// Measure makes one measure of what Incus and the file system say.
//
// Incus answers for btrfs and dir with the file system's free blocks, for zfs with the
// dataset's available bytes, for lvm with the thin pool's data. That is taken as it is, but
// for btrfs, where free blocks include the room inside metadata chunks and say nothing of
// whether a new chunk can be made: there the file system's own count decides, and without it
// Incus's number is only an upper bound.
func Measure(in Input) Space {
	if in.Total == 0 {
		return Space{Known: No}
	}
	space := Space{Total: in.Total, Used: in.Used, Free: minus(in.Total, in.Used), Known: Yes}
	switch b := in.Btrfs; {
	case in.Driver != "btrfs":
	case b == nil:
		space.Known = AtMost
	default:
		unallocated := minus(in.Total, b.DataDisk+b.MetaDisk+b.SystemDisk)
		data := minus(b.DataTotal, b.DataUsed) + unallocated/copies(b.DataDisk, b.DataTotal, 1)
		metadata := minus(b.MetaTotal, b.MetaUsed+b.Reserve) + unallocated/copies(b.MetaDisk, b.MetaTotal, 2)
		if metadata < MetadataFloor {
			data, space.Cap = 0, CapMetadata
		}
		space.Free = min(space.Free, data)
	}
	if f := in.File; f != nil {
		// What the file may still take from the disk under it: all that is free in the pool
		// when the file cannot be looked at, else the part of it that was never written.
		grows := minus(in.Total, in.Used)
		if f.Size > 0 {
			grows = minus(f.Size, f.OnDisk)
		}
		if f.HostFree < grows && f.HostFree < space.Free {
			space.Free, space.Cap = f.HostFree, CapFile
		}
	}
	return space
}

// Build is what a day of heavy building may write: 10 GiB, or a tenth of a pool smaller than
// 100 GiB. A clean build tree of a large Rust or C++ project with a container image or two is
// a few GiB, and on a pool that copies on write, a snapshot from before an `up` keeps the old
// copy of everything rewritten, which doubles it.
func (s Space) Build() uint64 { return min(BuildMost, s.Total/10) }

// Low reports whether the pool is nearly full: less is free than the next sleep needs (need,
// the VM's whole memory) and a day of building. Once it was low it stays low until half a day
// more is free again, so that a pool at the limit does not raise and end the alarm by turns.
// A pool nothing is known of is not low.
func (s Space) Low(need uint64, wasLow bool) bool {
	if s.Known == No {
		return false
	}
	limit := need + s.Build()
	if wasLow {
		limit += s.Build() / 2
	}
	return s.Free < limit
}

// Fits reports whether need bytes can still be written. A pool nothing is known of is not
// said to be too full.
func (s Space) Fits(need uint64) bool { return s.Known == No || s.Free >= need }
