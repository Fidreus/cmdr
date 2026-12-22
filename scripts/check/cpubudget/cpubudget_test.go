package cpubudget

import (
	"bufio"
	"fmt"
	"os"
	"os/exec"
	"slices"
	"strconv"
	"strings"
	"testing"
	"time"
)

// The budget is between processes, so the tests hold cores from real ones. A helper
// prints a line per grant and gives it up when its stdin closes.
const helperEnv = "CPUBUDGET_TEST_HELPER"

func TestMain(m *testing.M) {
	if spec := os.Getenv(helperEnv); spec != "" {
		runHelper(spec)
		return
	}
	os.Exit(m.Run())
}

// runHelper: "<dir> <cores> <want> <rounds> <hold ms>"; hold 0 keeps the grant until stopped.
func runHelper(spec string) {
	f := strings.Fields(spec)
	n := func(i int) int { v, _ := strconv.Atoi(f[i]); return v }
	b, err := Open(f[0], n(1))
	if err != nil {
		panic(err)
	}
	for range n(3) {
		g, err := b.Acquire(n(2), Holder{Run: "helper", Lane: "lane-" + f[2]})
		if err != nil {
			panic(err)
		}
		fmt.Println("got", time.Now().UnixMilli())
		if n(4) == 0 {
			_, _ = bufio.NewReader(os.Stdin).ReadString('\n')
		}
		time.Sleep(time.Duration(n(4)) * time.Millisecond)
		g.Release()
	}
}

type helper struct {
	cmd *exec.Cmd
	out *bufio.Reader
}

func startHelper(t *testing.T, dir string, cores, want, rounds, holdMs int) *helper {
	t.Helper()
	cmd := exec.Command(os.Args[0])
	cmd.Env = append(os.Environ(), fmt.Sprintf("%s=%s %d %d %d %d", helperEnv, dir, cores, want, rounds, holdMs))
	stdin, err := cmd.StdinPipe()
	if err != nil {
		t.Fatal(err)
	}
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		t.Fatal(err)
	}
	if err := cmd.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = stdin.Close(); _ = cmd.Process.Kill(); _ = cmd.Wait() })
	return &helper{cmd: cmd, out: bufio.NewReader(stdout)}
}

func (h *helper) waitGrant(t *testing.T) {
	t.Helper()
	if line, err := h.out.ReadString('\n'); err != nil || !strings.HasPrefix(line, "got") {
		t.Fatalf("the helper never got its cores: %q, %v", line, err)
	}
}

func openTest(t *testing.T, dir string, cores int) *Budget {
	t.Helper()
	b, err := Open(dir, cores)
	if err != nil {
		t.Fatal(err)
	}
	return b
}

// acquireAsync reports the grant once it lands.
func acquireAsync(t *testing.T, b *Budget, want int) chan *Grant {
	t.Helper()
	got := make(chan *Grant, 1)
	go func() {
		g, err := b.Acquire(want, Holder{Run: "test", Lane: "lane"})
		if err != nil {
			t.Errorf("Acquire: %v", err)
		}
		got <- g
	}()
	return got
}

func expectGrant(t *testing.T, got chan *Grant, why string) *Grant {
	t.Helper()
	select {
	case g := <-got:
		return g
	case <-time.After(10 * time.Second):
		t.Fatalf("no grant: %s", why)
		return nil
	}
}

func expectNoGrant(t *testing.T, got chan *Grant, why string) {
	t.Helper()
	select {
	case <-got:
		t.Fatalf("granted too much: %s", why)
	case <-time.After(300 * time.Millisecond):
	}
}

func TestProcessesShareOneBudget(t *testing.T) {
	dir := t.TempDir()
	startHelper(t, dir, 8, 5, 1, 0).waitGrant(t)
	b := openTest(t, dir, 8)

	fits := expectGrant(t, acquireAsync(t, b, 3), "5 + 3 fit in 8")
	over := acquireAsync(t, b, 1)
	expectNoGrant(t, over, "all 8 cores are out")
	fits.Release()
	expectGrant(t, over, "3 cores came back").Release()
}

// The reason a core is a lock: nothing has to clean up after a run that died.
func TestAKilledProcessGivesItsCoresBack(t *testing.T) {
	dir := t.TempDir()
	holder := startHelper(t, dir, 8, 8, 1, 0)
	holder.waitGrant(t)
	got := acquireAsync(t, openTest(t, dir, 8), 8)
	expectNoGrant(t, got, "the other process has them all")
	_ = holder.cmd.Process.Kill()
	expectGrant(t, got, "the holder is dead").Release()
}

func TestAnOversizedRequestTakesTheWholeBudget(t *testing.T) {
	b := openTest(t, t.TempDir(), 2)
	expectGrant(t, acquireAsync(t, b, 11), "it can't wait for cores that don't exist").Release()
}

// A stream of small requests from other runs must not keep a big one waiting.
func TestABigRequestIsNotStarvedBySmallOnes(t *testing.T) {
	dir := t.TempDir()
	for range 4 {
		startHelper(t, dir, 8, 3, 10_000, 100).waitGrant(t)
	}
	b := openTest(t, dir, 8)
	for range 5 {
		start := time.Now()
		expectGrant(t, acquireAsync(t, b, 8), "small requests kept passing it").Release()
		if waited := time.Since(start); waited > 5*time.Second {
			t.Errorf("the big request waited %s behind 100 ms lanes", waited)
		}
	}
}

func TestHoldersNamesWhoHasTheCores(t *testing.T) {
	dir := t.TempDir()
	h := startHelper(t, dir, 8, 5, 1, 0)
	h.waitGrant(t)
	b := openTest(t, dir, 8)
	b2, err := b.Acquire(1, Holder{Run: "mine", Lane: "light"})
	if err != nil {
		t.Fatal(err)
	}
	b2.Release() // its label stays in the file and must not be reported
	got := b.Holders()
	if !slices.ContainsFunc(got, func(o Holder) bool { return o.Pid == h.cmd.Process.Pid && o.Cores == 5 && o.Lane == "lane-5" }) || len(got) != 1 {
		t.Errorf("got %+v, want the helper's 5 cores alone", got)
	}
}

func TestAnUncontendedGrantIsInstant(t *testing.T) {
	b := openTest(t, t.TempDir(), 16)
	start := time.Now()
	expectGrant(t, acquireAsync(t, b, 8), "nothing else is running").Release()
	if took := time.Since(start); took > time.Second {
		t.Errorf("took %s", took)
	}
}
