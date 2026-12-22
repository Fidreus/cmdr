// Package cpubudget shares one CPU budget between every check run on the machine.
//
// A core is a file, and holding it is holding that file's exclusive lock
// (`filelock`), so the kernel gives a killed or crashed run's cores back. A request
// takes all its cores before it runs. Only one request at a time collects them, the
// one holding the queue lock: two half-served requests could otherwise wait for each
// other forever, and small ones could keep slipping past a big one.
//
// ❗ Acquire last. A caller already holding cores must never wait for something
// another caller takes before its cores, or the two can deadlock.
// `../DETAILS.md` § "The shared CPU budget".
package cpubudget

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"time"

	"cmdr/scripts/check/filelock"
)

// pollInterval is how often the request at the front looks for a freed core.
const pollInterval = 50 * time.Millisecond

// Holder says who holds cores, for the line a waiting run prints.
type Holder struct {
	Pid   int       `json:"pid"`
	Run   string    `json:"run"`  // the checkout's directory name
	Lane  string    `json:"lane"` // the check's CLI name
	Since time.Time `json:"since"`
	Cores int       `json:"-"` // how many it holds, counted by Holders
}

// Budget is the machine's shared cores, as one run sees them.
type Budget struct {
	dir   string
	cores int
}

// Grant is a number of cores held until Release, or until the process ends.
type Grant struct {
	files []*os.File
}

// Open returns the budget kept in dir, creating the dir. Runs that see different core
// counts still share: each uses the first `cores` files.
func Open(dir string, cores int) (*Budget, error) {
	if cores < 1 {
		return nil, fmt.Errorf("a CPU budget needs at least one core, got %d", cores)
	}
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return nil, err
	}
	return &Budget{dir: dir, cores: cores}, nil
}

// Cores is the budget's size.
func (b *Budget) Cores() int { return b.cores }

// Acquire blocks until it holds want cores (the whole budget at most).
func (b *Budget) Acquire(want int, who Holder) (*Grant, error) {
	want = max(1, min(want, b.cores))
	who.Pid = os.Getpid()
	who.Since = time.Now()
	label, err := json.Marshal(who)
	if err != nil {
		return nil, err
	}

	queue, err := os.OpenFile(filepath.Join(b.dir, "queue.lock"), os.O_CREATE|os.O_RDWR, 0o644)
	if err != nil {
		return nil, err
	}
	defer func() { _ = queue.Close() }()
	if err := filelock.Lock(queue); err != nil {
		return nil, err
	}

	grant := &Grant{}
	taken := make([]bool, b.cores)
	for {
		for core := 0; core < b.cores && len(grant.files) < want; core++ {
			if taken[core] {
				continue
			}
			f, err := b.tryCore(core)
			if err != nil {
				grant.Release()
				return nil, err
			}
			if f == nil {
				continue
			}
			taken[core] = true
			grant.files = append(grant.files, f)
			// Only a label for the waiting line, so a failed write changes nothing.
			if f.Truncate(0) == nil {
				_, _ = f.WriteAt(label, 0)
			}
		}
		if len(grant.files) == want {
			return grant, nil
		}
		time.Sleep(pollInterval)
	}
}

// tryCore locks one core's file, or returns nil when another holder has it.
func (b *Budget) tryCore(core int) (*os.File, error) {
	f, err := os.OpenFile(b.corePath(core), os.O_CREATE|os.O_RDWR, 0o644)
	if err != nil {
		return nil, err
	}
	ok, err := filelock.TryLock(f)
	if !ok || err != nil {
		_ = f.Close()
		return nil, err
	}
	return f, nil
}

func (b *Budget) corePath(core int) string {
	return filepath.Join(b.dir, fmt.Sprintf("core-%02d.lock", core))
}

// Release gives the cores back. Safe on nil, and more than once.
func (g *Grant) Release() {
	if g == nil {
		return
	}
	for _, f := range g.files {
		_ = f.Close()
	}
	g.files = nil
}

// Holders lists who holds cores right now, in core order.
func (b *Budget) Holders() []Holder {
	out := make([]Holder, 0, b.cores)
	index := map[string]int{}
	for core := range b.cores {
		f, err := b.tryCore(core)
		if err != nil {
			continue
		}
		if f != nil { // free: its label is a past holder's
			_ = f.Close()
			continue
		}
		var h Holder
		raw, err := os.ReadFile(b.corePath(core))
		if err != nil || json.Unmarshal(raw, &h) != nil {
			continue
		}
		key := fmt.Sprintf("%d %s", h.Pid, h.Lane)
		if i, ok := index[key]; ok {
			out[i].Cores++
			continue
		}
		index[key] = len(out)
		h.Cores = 1
		out = append(out, h)
	}
	return out
}
