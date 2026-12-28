//go:build !android

package main

/*
#include <stdlib.h>
#include <stdint.h>
*/
import "C"
import (
	"unsafe"

	"github.com/hipete12/mobile-rclone/go-core/pkg/rpc"
)

var globalDispatcher = rpc.NewDispatcher()

//export GoCallJson
func GoCallJson(method *C.char, payload *C.char) *C.char {
	m := C.GoString(method)
	p := C.GoString(payload)
	res := globalDispatcher.Dispatch(m, p)
	return C.CString(res)
}

//export GoReadHandleBytes
func GoReadHandleBytes(handleID C.int64_t, offset C.int64_t, length C.int32_t, outLen *C.int32_t) unsafe.Pointer {
	data, err := globalDispatcher.ReadHandleBytes(int64(handleID), int64(offset), int(length))
	if err != nil {
		*outLen = -1
		return nil
	}
	*outLen = C.int32_t(len(data))
	if len(data) == 0 {
		return nil
	}
	buf := C.malloc(C.size_t(len(data)))
	if buf == nil {
		*outLen = -1
		return nil
	}
	copy((*[1 << 30]byte)(buf)[:len(data):len(data)], data)
	return buf
}

//export GoFree
func GoFree(ptr unsafe.Pointer) {
	if ptr != nil {
		C.free(ptr)
	}
}

func main() {}
