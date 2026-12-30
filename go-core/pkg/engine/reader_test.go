package engine

import (
	"bytes"
	"context"
	"errors"
	"io"
	"testing"

	"github.com/rclone/rclone/fs"
)

// cutObject answers every request with at most `perRequest` bytes, like a connection that is lost.
type cutObject struct {
	fs.Object
	data       []byte
	perRequest int
	requests   int
}

func (o *cutObject) Open(_ context.Context, options ...fs.OpenOption) (io.ReadCloser, error) {
	o.requests++
	start := options[0].(*fs.RangeOption).Start
	part := o.data[start:min(int(start)+o.perRequest, len(o.data))]
	return io.NopCloser(bytes.NewReader(part)), nil
}

func TestReadHandleGoesOnAfterALostConnection(t *testing.T) {
	object := &cutObject{data: deterministicPayload(100_000), perRequest: 30_000}
	h := &openRemoteHandle{obj: object, size: int64(len(object.data))}
	var got []byte
	for len(got) < len(object.data) {
		part, err := h.readAt(context.Background(), int64(len(got)), 64*1024)
		if err != nil {
			t.Fatal(err)
		}
		if want := min(64*1024, len(object.data)-len(got)); len(part) != want {
			t.Fatalf("got %d of %d bytes at %d", len(part), want, len(got))
		}
		got = append(got, part...)
	}
	if !bytes.Equal(got, object.data) {
		t.Fatal("wrong content")
	}
	// A short step forward skips bytes, also over a lost connection.
	if part, err := h.readAt(context.Background(), 20_000, 5_000); err != nil || !bytes.Equal(part, object.data[20_000:25_000]) {
		t.Fatal(err)
	}
	if part, err := h.readAt(context.Background(), 60_000, 5_000); err != nil || !bytes.Equal(part, object.data[60_000:65_000]) {
		t.Fatal(err)
	}
}

func TestReadHandleReportsAFileThatEndsTooEarly(t *testing.T) {
	object := &cutObject{data: make([]byte, 1000), perRequest: 1000}
	h := &openRemoteHandle{obj: object, size: 2000}
	_, err := h.readAt(context.Background(), 0, 1000)
	if err != nil {
		t.Fatal(err)
	}
	if _, err = h.readAt(context.Background(), 500, 1000); !errors.Is(err, io.EOF) {
		t.Fatalf("a file that is too short was read without an error: %v", err)
	}
	if object.requests > 10 {
		t.Fatalf("%d requests", object.requests)
	}
}
