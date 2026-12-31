package checks

import (
	"net/http"
	"net/http/httptest"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

// A Nextcloud that is still installing itself must not reach the cells: they'd all fail on a refused
// connection, which reads as 15 broken tests.
func TestWaitForHTTPAnswerWaitsUntilTheServerServes(t *testing.T) {
	var asked atomic.Int32
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		if asked.Add(1) < 3 {
			w.WriteHeader(http.StatusServiceUnavailable)
		}
	}))
	defer server.Close()

	if err := waitForHTTPAnswer(server.URL, 5*time.Second, time.Millisecond); err != nil {
		t.Fatalf("the server served on the third request, yet: %v", err)
	}
	if got := asked.Load(); got != 3 {
		t.Errorf("asked %d times, want 3", got)
	}
}

func TestWaitForHTTPAnswerNamesWhatItLastHeard(t *testing.T) {
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		w.WriteHeader(http.StatusServiceUnavailable)
	}))
	defer server.Close()

	err := waitForHTTPAnswer(server.URL, 20*time.Millisecond, time.Millisecond)
	if err == nil || !strings.Contains(err.Error(), "503") {
		t.Errorf("want an error with the last status, got %v", err)
	}

	server.Close()
	if err := waitForHTTPAnswer(server.URL, 20*time.Millisecond, time.Millisecond); err == nil {
		t.Error("a server that refuses every connection must end in an error")
	}
}
