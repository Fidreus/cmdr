package main

import "testing"

func TestARerunKeepsAnswersAndAsksOnlyForTheMissingOnes(t *testing.T) {
	models := []Model{{Label: "Claude", ID: "a", Modes: []string{modeMemory, modeSearch}, Asks: 1}}
	earlier := Run{Answers: []Answer{
		{Model: "a", Mode: modeMemory, Prompt: "First?", Ask: 1, Reply: &Reply{Text: "kept"}},
		{Model: "a", Mode: modeSearch, Prompt: "First?", Error: "status 503"},
		{Model: "a", Mode: modeMemory, Prompt: "Reworded since", Ask: 1, Reply: &Reply{Text: "stale"}},
	}}
	run := plan("2026-01-01", []Prompt{{Text: "First?"}, {Text: "Second?"}}, models, earlier)
	if len(run.Answers) != 4 || run.Answers[0].Reply == nil || run.Answers[0].Reply.Text != "kept" {
		t.Fatalf("unexpected plan: %+v", run.Answers)
	}
	if got := len(pending(run, "", 0)); got != 3 {
		t.Errorf("%d pending, want 3", got)
	}
	if got := len(pending(run, "claude", 2)); got != 2 {
		t.Errorf("%d pending for prompt 2, want 2", got)
	}
	if got := len(pending(run, "gemini", 0)); got != 0 {
		t.Errorf("%d pending for another model, want 0", got)
	}
}

func TestAModelAskedSeveralTimesGetsThatManyAnswersPerPrompt(t *testing.T) {
	models := []Model{{Label: "Claude", ID: "a", Modes: []string{modeSearch}, Asks: 3}}
	earlier := Run{Answers: []Answer{{Model: "a", Mode: modeSearch, Prompt: "First?", Ask: 2, Reply: &Reply{Text: "kept"}}}}
	run := plan("2026-01-01", []Prompt{{Text: "First?", Group: "Humans"}}, models, earlier)
	if len(run.Answers) != 3 || run.Answers[1].Reply == nil || run.Answers[1].Group != "Humans" {
		t.Fatalf("unexpected plan: %+v", run.Answers)
	}
	if got := len(pending(run, "", 0)); got != 2 {
		t.Errorf("%d pending, want 2", got)
	}
}
