package main

import (
	"fmt"
	"regexp"
	"strconv"
	"strings"
)

// Model is one line of the note's `## Models` section.
type Model struct {
	Label string   `json:"label"`
	API   string   `json:"api"`
	ID    string   `json:"id"`
	Modes []string `json:"modes"`
	// Asks is how often each prompt goes to the model, to even out answers that vary from one ask to the next.
	Asks int `json:"asks"`
}

// Prompt is one numbered line of the note's `## Prompts` section, under its `###` group.
type Prompt struct {
	Text  string `json:"text"`
	Group string `json:"group,omitempty"`
}

const (
	modeMemory = "memory"
	modeSearch = "search"
)

var (
	modelLine  = regexp.MustCompile("^- ([^:]+): (anthropic|openrouter) `([^`]+)`, (memory \\+ search|memory|search)(?:, (\\d+) asks)?$")
	promptLine = regexp.MustCompile(`^(\d+)\. (.+)$`)
)

// parseNote reads the prompts and models out of the vault note, which is their single source.
// A malformed bullet is refused: a silently dropped model would read as a change in the trend.
func parseNote(note string) ([]Prompt, []Model, error) {
	var prompts []Prompt
	var models []Model
	section, group := "", ""
	for line := range strings.Lines(note) {
		line = strings.TrimSpace(line)
		if heading, ok := strings.CutPrefix(line, "## "); ok {
			section, group = heading, ""
			continue
		}
		if heading, ok := strings.CutPrefix(line, "### "); ok {
			group = heading
			continue
		}
		switch section {
		case "Prompts":
			m := promptLine.FindStringSubmatch(line)
			if m == nil {
				continue
			}
			if want := fmt.Sprint(len(prompts) + 1); m[1] != want {
				return nil, nil, fmt.Errorf("prompt numbered %s where %s was expected", m[1], want)
			}
			prompts = append(prompts, Prompt{Text: m[2], Group: group})
		case "Models":
			if !strings.HasPrefix(line, "- ") {
				continue
			}
			m := modelLine.FindStringSubmatch(line)
			if m == nil {
				return nil, nil, fmt.Errorf("can't read this model line: %s", line)
			}
			asks := 1
			if m[5] != "" {
				var err error
				if asks, err = strconv.Atoi(m[5]); err != nil || asks < 1 {
					return nil, nil, fmt.Errorf("can't ask %q times: %s", m[5], line)
				}
			}
			models = append(models, Model{Label: m[1], API: m[2], ID: m[3], Modes: strings.Split(m[4], " + "), Asks: asks})
		}
	}
	if len(prompts) == 0 || len(models) == 0 {
		return nil, nil, fmt.Errorf("found %d prompts and %d models, need at least one of each", len(prompts), len(models))
	}
	return prompts, models, nil
}
