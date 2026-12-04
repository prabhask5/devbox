package gateway

import (
	"io/fs"
	"syscall"
)

// ownerOf is the user id that owns a file, or -1 when the system does not say.
func ownerOf(info fs.FileInfo) int {
	if stat, ok := info.Sys().(*syscall.Stat_t); ok {
		return int(stat.Uid)
	}
	return -1
}
