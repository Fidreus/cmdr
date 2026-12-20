package main

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// The launch gate is only worth something while the release pipeline runs it on what it uploads,
// after the signing material is gone and before the upload.
func TestTheReleasePipelineLaunchesWhatItUploads(t *testing.T) {
	raw, err := os.ReadFile(filepath.Join("..", "..", ".github", "workflows", "release-pipeline.yml"))
	if err != nil {
		t.Fatal(err)
	}
	workflow := string(raw)
	const step = "- name: Launch the app the release ships"
	start := strings.Index(workflow, step)
	if start < 0 {
		t.Fatalf("release-pipeline.yml has no step %q", step)
	}
	body := workflow[start+len(step):]
	if end := strings.Index(body, "- name:"); end >= 0 {
		body = body[:end]
	}
	for _, want := range []string{"scripts/macos-launch-check", "bundle/macos/Cmdr.app.tar.gz", "-frontend=", "-arch", "RELEASE_SKIP_LAUNCH_CHECK_TAG", "GITHUB_STEP_SUMMARY", "timeout-minutes:"} {
		if !strings.Contains(body, want) {
			t.Errorf("the launch step doesn't mention %s", want)
		}
	}
	removed := strings.Index(workflow, "- name: Remove the signing material")
	upload := strings.Index(workflow, "- name: Upload the build to the release")
	if removed < 0 || upload < 0 || removed >= start || start >= upload {
		t.Error("the launch step must run after the signing material is removed and before the upload")
	}
}
