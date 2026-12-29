package engine

import (
	"context"
	"errors"
	"io"
	"runtime"
	"sort"
	"sync"
	"time"
)

const (
	streamBlockSize = 256 << 10
	// Video, sound and a look at the index of the file can be read at the same time.
	streamMaxFetchers = 3
	// A gap this small is quicker to read through than to skip with a new request.
	streamReadThrough = 4
	streamFetchRetry  = 3
	// How long a remote connection is kept while the buffer is full or no player reads.
	streamFetchIdle = 30 * time.Second
	// Reading ahead starts small and grows with what is read, so that a look at the file, such as for
	// a preview picture, loads little. Whoever still reads after a while is a player and gets it all.
	streamFirstAhead  = 8
	streamPlayerAfter = 5 * time.Second
	// A failed part is tried again when a player needs it later than this.
	streamFailureAge = 2 * time.Second
)

// streamBufferBlocks is how much of a stream is kept in memory: 64 MiB on phones, else 128 MiB.
func streamBufferBlocks() int {
	if runtime.GOOS == "android" {
		return 256
	}
	return 512
}

var errStreamClosed = errors.New("engine: stream closed")

// streamBuffer reads a remote file ahead of the player and keeps the parts around the playing
// position in memory. Nothing is written to disk. All requests of one stream share it, so seeking
// back a little, or reading picture and sound separately, does not load anything twice.
type streamBuffer struct {
	ctx      context.Context
	open     func(ctx context.Context, start int64) (io.ReadCloser, error)
	size     int64
	capacity int
	ahead    int64

	mu       sync.Mutex
	changed  chan struct{}
	clock    uint64
	blocks   map[int64]*streamBlock
	spare    [][]byte
	failures map[int64]streamFailure
	fetchers map[*streamFetcher]struct{}
	readers  map[*streamReader]struct{}
}

type streamBlock struct {
	data []byte
	used uint64
}

type streamFailure struct {
	err error
	at  time.Time
}

type streamFetcher struct {
	next   int64
	wanted uint64
	cancel context.CancelFunc
}

func newStreamBuffer(
	ctx context.Context,
	size int64,
	capacity int,
	open func(ctx context.Context, start int64) (io.ReadCloser, error),
) *streamBuffer {
	b := &streamBuffer{
		ctx:      ctx,
		open:     open,
		size:     size,
		capacity: capacity,
		ahead:    int64(capacity) * 3 / 4,
		changed:  make(chan struct{}),
		blocks:   make(map[int64]*streamBlock),
		failures: make(map[int64]streamFailure),
		fetchers: make(map[*streamFetcher]struct{}),
		readers:  make(map[*streamReader]struct{}),
	}
	context.AfterFunc(ctx, func() {
		b.mu.Lock()
		defer b.mu.Unlock()
		b.blocks = make(map[int64]*streamBlock)
		b.spare = nil
		b.notify()
	})
	return b
}

func (b *streamBuffer) lastBlock() int64 { return (b.size - 1) / streamBlockSize }

func (b *streamBuffer) blockLen(block int64) int {
	return int(min(streamBlockSize, b.size-block*streamBlockSize))
}

// notify wakes everything that waits for a change. Callers hold the lock, as for all below.
func (b *streamBuffer) notify() {
	close(b.changed)
	b.changed = make(chan struct{})
}

func (b *streamBuffer) tick() uint64 {
	b.clock++
	return b.clock
}

// window is how many blocks from its position on are loaded for a reader.
func (b *streamBuffer) window(r *streamReader) int64 {
	if time.Since(r.opened) >= streamPlayerAfter {
		return b.ahead
	}
	return min(b.ahead, streamFirstAhead+2*(r.block-r.first))
}

// distance is how far ahead of the closest player a block is, or -1 when none will need it soon.
func (b *streamBuffer) distance(block int64) int64 {
	best := int64(-1)
	for r := range b.readers {
		if d := block - r.block; d >= 0 && d < b.window(r) && (best < 0 || d < best) {
			best = d
		}
	}
	return best
}

// needed tells whether a fetcher should go on with this block. It may still be a few blocks behind
// the player that counts on it, see streamReadThrough.
func (b *streamBuffer) needed(block int64) bool {
	for r := range b.readers {
		if block >= r.block-streamReadThrough && block < r.block+b.window(r) {
			return true
		}
	}
	return false
}

// ensure makes sure that the first missing part from the position of a reader on is being loaded.
func (b *streamBuffer) ensure(r *streamReader) {
	block, window := r.block, b.window(r)
	missing := block
	for ; missing <= b.lastBlock() && missing < block+window; missing++ {
		if b.blocks[missing] == nil {
			break
		}
	}
	if missing > b.lastBlock() || missing >= block+window {
		return
	}
	var oldest *streamFetcher
	for f := range b.fetchers {
		if f.next <= missing && missing-f.next <= streamReadThrough {
			f.wanted = b.tick()
			return
		}
		if oldest == nil || f.wanted < oldest.wanted {
			oldest = f
		}
	}
	// Enough is loaded. Waiting a little makes fewer and larger requests.
	if missing-block > window/2 {
		return
	}
	if failure, failed := b.failures[missing]; failed {
		if missing != block || time.Since(failure.at) < streamFailureAge {
			return
		}
		delete(b.failures, missing)
	}
	if len(b.fetchers) >= streamMaxFetchers {
		oldest.cancel()
		delete(b.fetchers, oldest)
	}
	ctx, cancel := context.WithCancel(b.ctx)
	f := &streamFetcher{next: missing, wanted: b.tick(), cancel: cancel}
	b.fetchers[f] = struct{}{}
	go b.fetch(ctx, f)
}

// room returns memory for a block, or nil when everything that is loaded is needed sooner.
func (b *streamBuffer) room(block int64) []byte {
	if n := len(b.spare); n > 0 {
		data := b.spare[n-1]
		b.spare = b.spare[:n-1]
		return data
	}
	if len(b.blocks)+len(b.fetchers) <= b.capacity {
		return make([]byte, streamBlockSize)
	}
	victim, used := int64(-1), uint64(0)
	farthest, far := int64(-1), b.distance(block)
	for n, loaded := range b.blocks {
		if d := b.distance(n); d < 0 {
			if victim < 0 || loaded.used < used {
				victim, used = n, loaded.used
			}
		} else if d > far {
			farthest, far = n, d
		}
	}
	if victim < 0 {
		victim = farthest
	}
	if victim < 0 {
		return nil
	}
	data := b.blocks[victim].data
	delete(b.blocks, victim)
	return data[:streamBlockSize]
}

// fetch loads one block after the other until it meets a loaded one or is not needed any more.
func (b *streamBuffer) fetch(ctx context.Context, f *streamFetcher) {
	var body io.ReadCloser
	var data []byte
	defer func() {
		if body != nil {
			_ = body.Close()
		}
		f.cancel()
		b.mu.Lock()
		defer b.mu.Unlock()
		delete(b.fetchers, f)
		if data != nil && b.ctx.Err() == nil {
			b.spare = append(b.spare, data)
		}
		b.notify()
	}()

	attempts := 0
	for {
		data = b.waitForRoom(ctx, f)
		if data == nil {
			return
		}
		var err error
		if body == nil {
			body, err = b.open(ctx, f.next*streamBlockSize)
			if err != nil {
				body = nil
			}
		}
		length := b.blockLen(f.next)
		if err == nil {
			_, err = io.ReadFull(body, data[:length])
		}
		if ctx.Err() != nil {
			return
		}
		b.mu.Lock()
		if err != nil {
			b.spare = append(b.spare, data)
			data = nil
			if body != nil {
				_ = body.Close()
				body = nil
			}
			attempts++
			if attempts >= streamFetchRetry {
				b.failures[f.next] = streamFailure{err: err, at: time.Now()}
				b.mu.Unlock()
				return
			}
			b.mu.Unlock()
			select {
			case <-ctx.Done():
				return
			case <-time.After(time.Duration(attempts) * 300 * time.Millisecond):
			}
			continue
		}
		attempts = 0
		b.blocks[f.next] = &streamBlock{data: data[:length], used: b.tick()}
		data = nil
		delete(b.failures, f.next)
		f.next++
		b.notify()
		done := f.next > b.lastBlock() || b.blocks[f.next] != nil
		b.mu.Unlock()
		if done {
			return
		}
	}
}

// waitForRoom waits until the next block of the fetcher is needed and there is memory for it.
func (b *streamBuffer) waitForRoom(ctx context.Context, f *streamFetcher) []byte {
	idle := time.NewTimer(streamFetchIdle)
	defer idle.Stop()
	// The window of a reader also grows with time.
	again := time.NewTicker(time.Second)
	defer again.Stop()
	for {
		b.mu.Lock()
		if ctx.Err() != nil {
			b.mu.Unlock()
			return nil
		}
		if b.needed(f.next) {
			if data := b.room(f.next); data != nil {
				b.mu.Unlock()
				return data
			}
		}
		changed := b.changed
		b.mu.Unlock()
		select {
		case <-changed:
		case <-again.C:
		case <-ctx.Done():
			return nil
		case <-idle.C:
			return nil
		}
	}
}

// loaded lists the byte ranges in memory, as start and end (exclusive).
func (b *streamBuffer) loaded() [][2]int64 {
	b.mu.Lock()
	numbers := make([]int64, 0, len(b.blocks))
	for n := range b.blocks {
		numbers = append(numbers, n)
	}
	b.mu.Unlock()
	sort.Slice(numbers, func(i, j int) bool { return numbers[i] < numbers[j] })
	ranges := make([][2]int64, 0, 4)
	for _, n := range numbers {
		start, end := n*streamBlockSize, n*streamBlockSize+int64(b.blockLen(n))
		if last := len(ranges) - 1; last >= 0 && ranges[last][1] == start {
			ranges[last][1] = end
		} else {
			ranges = append(ranges, [2]int64{start, end})
		}
	}
	return ranges
}

// streamReader reads one requested range through the buffer.
type streamReader struct {
	buffer *streamBuffer
	ctx    context.Context
	offset int64
	end    int64
	block  int64
	first  int64
	opened time.Time
}

// reader returns a reader for the bytes from start up to end (exclusive).
func (b *streamBuffer) reader(ctx context.Context, start, end int64) *streamReader {
	first := start / streamBlockSize
	r := &streamReader{
		buffer: b, ctx: ctx, offset: start, end: end, block: first, first: first, opened: time.Now(),
	}
	b.mu.Lock()
	defer b.mu.Unlock()
	b.readers[r] = struct{}{}
	b.notify()
	return r
}

func (r *streamReader) Close() error {
	b := r.buffer
	b.mu.Lock()
	defer b.mu.Unlock()
	delete(b.readers, r)
	return nil
}

func (r *streamReader) Read(p []byte) (int, error) {
	if r.offset >= r.end {
		return 0, io.EOF
	}
	b := r.buffer
	for {
		b.mu.Lock()
		if b.ctx.Err() != nil {
			b.mu.Unlock()
			return 0, errStreamClosed
		}
		if block := r.offset / streamBlockSize; block != r.block {
			r.block = block
			b.notify()
		}
		b.ensure(r)
		if loaded := b.blocks[r.block]; loaded != nil {
			loaded.used = b.tick()
			from := r.offset - r.block*streamBlockSize
			n := copy(p[:min(int64(len(p)), r.end-r.offset)], loaded.data[from:])
			r.offset += int64(n)
			b.mu.Unlock()
			return n, nil
		}
		if failure, failed := b.failures[r.block]; failed {
			b.mu.Unlock()
			return 0, failure.err
		}
		changed := b.changed
		b.mu.Unlock()
		select {
		case <-changed:
		case <-r.ctx.Done():
			return 0, r.ctx.Err()
		}
	}
}
