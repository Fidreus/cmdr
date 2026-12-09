package main

import "encoding/json"

// Constructors and writers only the tests use: fixture stylesheets parsed
// without imports, the real house table in one call, and the bless writers
// for the committed generated files. The run itself loads the real cascade
// (mustLoadCascade) and never writes a file.

// ParseCascade parses one self-contained stylesheet. An `@import` in it is an
// error: LoadCascade follows imports.
func ParseCascade(name, content string) (*Cascade, error) {
	p := &cascadeParser{out: &Cascade{}}
	if err := p.parseFile(name, content, nil); err != nil {
		return nil, err
	}
	return p.out, nil
}

// ParseAppCSS parses one self-contained token stylesheet and returns its
// house look table.
func ParseAppCSS(content string) (*VarTable, error) {
	c, err := ParseCascade("app.css", content)
	if err != nil {
		return nil, err
	}
	return c.Table(HouseLook), nil
}

// LoadVarTable builds the house look table from app.css and the token files
// it imports, each at its real place in the cascade.
func LoadVarTable(appCSSPath string) (*VarTable, error) {
	c, err := LoadCascade(appCSSPath)
	if err != nil {
		return nil, err
	}
	return c.Table(HouseLook), nil
}

// Look returns the look the table resolves.
func (v *VarTable) Look() Look {
	return v.look
}

// marshalGenerated renders a generated file's bytes: indented JSON (map keys
// sorted by encoding/json), with a trailing newline.
func marshalGenerated(v any) ([]byte, error) {
	out, err := json.MarshalIndent(v, "", "  ")
	if err != nil {
		return nil, err
	}
	return append(out, '\n'), nil
}
