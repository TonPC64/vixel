package vixelsign

import (
	"encoding/json"
	"os"
	"strings"
	"testing"
)

type goldenVector struct {
	Name      string `json:"name"`
	Key       string `json:"key"`
	Options   string `json:"options"`
	Source    string `json:"source"`
	Signature string `json:"signature"`
	Path      string `json:"path"`
}

func TestGoldenVectors(t *testing.T) {
	raw, err := os.ReadFile("../vectors.json")
	if err != nil {
		t.Fatalf("read vectors.json: %v", err)
	}
	var vectors []goldenVector
	if err := json.Unmarshal(raw, &vectors); err != nil {
		t.Fatalf("unmarshal vectors.json: %v", err)
	}

	for _, v := range vectors {
		cleanOpts := strings.TrimRight(strings.TrimLeft(v.Options, "/"), "/")
		cleanSrc := strings.TrimLeft(v.Source, "/")
		if got := SignPayload(v.Key, cleanOpts+"/"+cleanSrc); got != v.Signature {
			t.Errorf("%s: SignPayload = %q, want %q", v.Name, got, v.Signature)
		}
		if got := SignProxyPath(v.Key, v.Options, v.Source); got != v.Path {
			t.Errorf("%s: SignProxyPath = %q, want %q", v.Name, got, v.Path)
		}
		wantURL := "https://cdn.example.com" + v.Path
		if got := SignProxyURL("https://cdn.example.com/", v.Key, v.Options, v.Source); got != wantURL {
			t.Errorf("%s: SignProxyURL = %q, want %q", v.Name, got, wantURL)
		}
	}
}
