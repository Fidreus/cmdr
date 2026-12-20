package main

import (
	"bytes"
	"encoding/base64"
	"encoding/xml"
	"fmt"
	"io"
	"strconv"
	"strings"
	"time"
)

// parsePlist decodes an XML property list into Go values: a dict is map[string]any, an array
// []any, a string string, data []byte, a date time.Time, an integer int64, a real float64, and
// true/false bool. It's what `codesign -d --entitlements - --xml` prints and what a provisioning
// profile wraps. Binary plists aren't needed: neither source ever produces one.
func parsePlist(data []byte) (any, error) {
	dec := xml.NewDecoder(bytes.NewReader(data))
	// Apple's DOCTYPE names a DTD; the decoder never fetches it, and Strict stays on.
	for {
		tok, err := dec.Token()
		if err == io.EOF {
			return nil, fmt.Errorf("no <plist> element")
		}
		if err != nil {
			return nil, err
		}
		if start, ok := tok.(xml.StartElement); ok {
			if start.Name.Local != "plist" {
				return nil, fmt.Errorf("root element is <%s>, not <plist>", start.Name.Local)
			}
			value, err := nextValue(dec)
			if err != nil {
				return nil, err
			}
			if value == nil {
				return nil, fmt.Errorf("an empty <plist>")
			}
			return value, nil
		}
	}
}

// nextValue reads the next value element, or returns nil at its parent's end tag.
func nextValue(dec *xml.Decoder) (any, error) {
	for {
		tok, err := dec.Token()
		if err != nil {
			return nil, err
		}
		switch t := tok.(type) {
		case xml.EndElement:
			return nil, nil
		case xml.StartElement:
			return valueOf(dec, t)
		}
	}
}

func valueOf(dec *xml.Decoder, start xml.StartElement) (any, error) {
	switch start.Name.Local {
	case "dict":
		return dictOf(dec)
	case "array":
		return arrayOf(dec)
	case "true", "false":
		if err := dec.Skip(); err != nil {
			return nil, err
		}
		return start.Name.Local == "true", nil
	}
	var text string
	if err := dec.DecodeElement(&text, &start); err != nil {
		return nil, err
	}
	return scalarOf(start.Name.Local, text)
}

func dictOf(dec *xml.Decoder) (any, error) {
	out := map[string]any{}
	for {
		key, err := nextValue(dec)
		if err != nil {
			return nil, err
		}
		if key == nil {
			return out, nil
		}
		name, ok := key.(plistKey)
		if !ok {
			return nil, fmt.Errorf("a <dict> entry that isn't a <key>")
		}
		value, err := nextValue(dec)
		if err != nil {
			return nil, err
		}
		if value == nil {
			return nil, fmt.Errorf("key %q has no value", name)
		}
		if _, dup := out[string(name)]; dup {
			return nil, fmt.Errorf("key %q appears twice", name)
		}
		out[string(name)] = value
	}
}

func arrayOf(dec *xml.Decoder) (any, error) {
	out := []any{}
	for {
		value, err := nextValue(dec)
		if err != nil {
			return nil, err
		}
		if value == nil {
			return out, nil
		}
		if _, ok := value.(plistKey); ok {
			return nil, fmt.Errorf("a <key> inside an <array>")
		}
		out = append(out, value)
	}
}

func scalarOf(kind, text string) (any, error) {
	switch kind {
	case "key":
		return plistKey(text), nil
	case "string":
		return text, nil
	case "integer":
		return strconv.ParseInt(strings.TrimSpace(text), 10, 64)
	case "real":
		return strconv.ParseFloat(strings.TrimSpace(text), 64)
	case "date":
		return time.Parse(time.RFC3339, strings.TrimSpace(text))
	case "data":
		clean := strings.Map(func(r rune) rune {
			if r == ' ' || r == '\t' || r == '\n' || r == '\r' {
				return -1
			}
			return r
		}, text)
		return base64.StdEncoding.DecodeString(clean)
	}
	return nil, fmt.Errorf("unknown plist element <%s>", kind)
}

// plistKey keeps a dict's <key> apart from a <string> value while decoding.
type plistKey string
