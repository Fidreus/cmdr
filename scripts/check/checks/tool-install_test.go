package checks

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"crypto/sha256"
	"encoding/hex"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"regexp"
	"testing"
	"time"
)

// Every OS and CPU a CI lane or a dev Mac runs nextest on has a prebuilt, or that host quietly
// goes back to compiling it for minutes.
func TestPinnedPrebuiltsCoverTheHosts(t *testing.T) {
	hex64 := regexp.MustCompile(`^[0-9a-f]{64}$`)
	for tool, c := range map[string]struct {
		assets map[string]releaseAsset
		hosts  []string
	}{
		"cargo-nextest": {nextestAssets, []string{"darwin/arm64", "linux/amd64", "linux/arm64", "windows/amd64"}},
		"cargo-machete": {cargoMacheteAssets, []string{"darwin/arm64", "linux/amd64", "linux/arm64"}},
		"cargo-about":   {cargoAboutAssets, []string{"darwin/arm64", "linux/amd64", "linux/arm64"}},
	} {
		for _, host := range c.hosts {
			if _, ok := c.assets[host]; !ok {
				t.Errorf("%s has no prebuilt for %s", tool, host)
			}
		}
		for host, asset := range c.assets {
			if asset.triple == "" || !hex64.MatchString(asset.sha256) {
				t.Errorf("%s's %s entry isn't a triple and a sha256: %+v", tool, host, asset)
			}
		}
	}
}

func TestExecutableName(t *testing.T) {
	if got := executableName("cargo-nextest", "windows"); got != "cargo-nextest.exe" {
		t.Errorf("on Windows: %q", got)
	}
	if got := executableName("cargo-nextest", "linux"); got != "cargo-nextest" {
		t.Errorf("on Linux: %q", got)
	}
}

// tarballWith is a gzipped tarball holding one executable, nested the way release tarballs nest it.
func tarballWith(t *testing.T, name, content string) []byte {
	t.Helper()
	var buf bytes.Buffer
	zipped := gzip.NewWriter(&buf)
	archive := tar.NewWriter(zipped)
	if err := archive.WriteHeader(&tar.Header{Name: "tool-1.0/" + name, Mode: 0o755, Size: int64(len(content)), Typeflag: tar.TypeReg}); err != nil {
		t.Fatal(err)
	}
	if _, err := archive.Write([]byte(content)); err != nil {
		t.Fatal(err)
	}
	if err := archive.Close(); err != nil {
		t.Fatal(err)
	}
	if err := zipped.Close(); err != nil {
		t.Fatal(err)
	}
	return buf.Bytes()
}

func TestInstallPinnedBinary(t *testing.T) {
	saved := downloadRetryDelays
	downloadRetryDelays = []time.Duration{0, 0}
	t.Cleanup(func() { downloadRetryDelays = saved })

	tarball := tarballWith(t, "tool.exe", "the binary")
	sum := sha256.Sum256(tarball)
	pin := hex.EncodeToString(sum[:])
	failures := 0
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		if failures > 0 {
			failures--
			w.WriteHeader(http.StatusBadGateway)
			return
		}
		_, _ = w.Write(tarball)
	}))
	t.Cleanup(server.Close)

	t.Run("installs after two failed tries", func(t *testing.T) {
		failures = 2
		destination := filepath.Join(t.TempDir(), "bin", "tool.exe")
		if err := InstallPinnedBinary(server.URL, pin, "tool.exe", destination); err != nil {
			t.Fatal(err)
		}
		if got, err := os.ReadFile(destination); err != nil || string(got) != "the binary" {
			t.Errorf("installed %q, %v", got, err)
		}
	})
	t.Run("gives up after the third", func(t *testing.T) {
		failures = 3
		if err := InstallPinnedBinary(server.URL, pin, "tool.exe", filepath.Join(t.TempDir(), "tool.exe")); err == nil {
			t.Error("a server that never answered 200 installed something")
		}
	})
	t.Run("a changed asset installs nothing", func(t *testing.T) {
		failures = 0
		destination := filepath.Join(t.TempDir(), "tool.exe")
		other := sha256.Sum256([]byte("another build"))
		if err := InstallPinnedBinary(server.URL, hex.EncodeToString(other[:]), "tool.exe", destination); err == nil {
			t.Error("a tarball that doesn't match its pin was installed")
		}
		if _, err := os.Stat(destination); !os.IsNotExist(err) {
			t.Errorf("something was left at the destination: %v", err)
		}
	})
}

func TestCargoToolVersionIs(t *testing.T) {
	cases := []struct {
		name   string
		output string
		tool   string
		want   string
		match  bool
	}{
		{"the pinned version", "cargo-nextest 0.9.136 (1d5bf1ec9 2026-05-16)\nrelease: 0.9.136\n", "cargo-nextest", "0.9.136", true},
		{"an older install", "cargo-nextest 0.9.120 (abc 2026-01-02)\n", "cargo-nextest", "0.9.136", false},
		{"a version with the pin as its prefix", "cargo-nextest 0.9.1360 (abc 2026-01-02)\n", "cargo-nextest", "0.9.136", false},
		{"no output", "", "cargo-nextest", "0.9.136", false},
		{"cargo's unknown-command error", "error: no such command: `nextest`\n", "cargo-nextest", "0.9.136", false},
		{"cargo-deny at the pin", "cargo-deny 0.19.6\n", "cargo-deny", "0.19.6", true},
		{"a stale cargo-deny", "cargo-deny 0.18.9\n", "cargo-deny", "0.19.6", false},
		{"another tool at the same version", "cargo-nextest 0.19.6\n", "cargo-deny", "0.19.6", false},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			if got := cargoToolVersionIs(tc.output, tc.tool, tc.want); got != tc.match {
				t.Errorf("cargoToolVersionIs(%q, %q, %q) = %v, want %v", tc.output, tc.tool, tc.want, got, tc.match)
			}
		})
	}
}
