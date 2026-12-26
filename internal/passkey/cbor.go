package passkey

import (
	"encoding/binary"
	"errors"
)

var errCBOR = errors.New("not the CBOR a passkey is written in")

// decode reads one CBOR value and returns what follows it. It knows what authenticators write:
// integers, byte and text strings, arrays, maps, and the simple values. Integers are int64, maps
// are map[any]any.
func decode(data []byte, depth int) (value any, rest []byte, err error) {
	if len(data) == 0 || depth > 8 {
		return nil, nil, errCBOR
	}
	kind, small := data[0]>>5, data[0]&0x1f
	data = data[1:]
	var n uint64
	switch {
	case small < 24:
		n = uint64(small)
	case small == 24 && len(data) >= 1:
		n, data = uint64(data[0]), data[1:]
	case small == 25 && len(data) >= 2:
		n, data = uint64(binary.BigEndian.Uint16(data)), data[2:]
	case small == 26 && len(data) >= 4:
		n, data = uint64(binary.BigEndian.Uint32(data)), data[4:]
	case small == 27 && len(data) >= 8:
		n, data = binary.BigEndian.Uint64(data), data[8:]
	default: // lengths left open are not written by authenticators (CTAP2's canonical form)
		return nil, nil, errCBOR
	}
	if n > 1<<62 {
		return nil, nil, errCBOR
	}
	switch kind {
	case 0:
		return int64(n), data, nil //nolint:gosec // bounded above
	case 1:
		return -1 - int64(n), data, nil //nolint:gosec // bounded above
	case 2, 3:
		if n > uint64(len(data)) {
			return nil, nil, errCBOR
		}
		if kind == 3 {
			return string(data[:n]), data[n:], nil
		}
		return data[:n:n], data[n:], nil
	case 4:
		if n > uint64(len(data)) {
			return nil, nil, errCBOR
		}
		list := make([]any, 0, n)
		for range n {
			var item any
			if item, data, err = decode(data, depth+1); err != nil {
				return nil, nil, err
			}
			list = append(list, item)
		}
		return list, data, nil
	case 5:
		if n > uint64(len(data)) {
			return nil, nil, errCBOR
		}
		m := make(map[any]any, n)
		for range n {
			var k, v any
			if k, data, err = decode(data, depth+1); err != nil {
				return nil, nil, err
			}
			switch k.(type) {
			case int64, string:
			default:
				return nil, nil, errCBOR
			}
			if v, data, err = decode(data, depth+1); err != nil {
				return nil, nil, err
			}
			m[k] = v
		}
		return m, data, nil
	case 7:
		switch small {
		case 20:
			return false, data, nil
		case 21:
			return true, data, nil
		case 22, 23:
			return nil, data, nil
		}
	}
	return nil, nil, errCBOR
}
