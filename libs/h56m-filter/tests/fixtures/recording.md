# Answers of Betterleaks to filters

`betterleaks-filters.jsonl` holds what Betterleaks v2.0.3 (commit `bc75d2b1c15aa90276023ec7fd4c61ef5853af76`) answers to 609 filters. `answers_like_betterleaks` in `src/machine.rs` runs each of them and compares. 359 were written by hand, one or more for each operator, function and corner of the language; the others are random filters that h56m once answered in another way.

Each line has the filter, the secret of the finding, its named groups (`captures`, or `null` when the regex has none) and the answer: `true` drops the finding, `false` keeps it, `error` means that the filter fails on this finding, which keeps it, and `refused` means that the rule does not load. `level` is the confidence that `setConfidence` left behind, if any. The other fields of the finding follow from the secret, as `finding` below writes them.

Filters that Betterleaks answers and h56m refuses on purpose, such as those with a map or a `|` pipe, are left out; the tests of `src/check.rs`, `src/early.rs` and `src/parse.rs` check what h56m says about them. Record on an x86-64 machine, because Go leaves `int` of a number outside 64 bits to the processor.

To record the answers again, or to add filters, save the program below as `cmd/recordfilters/main.go` in a Betterleaks checkout of that commit and give it lines with `filter`, `secret` and `captures`.

```sh
go run ./cmd/recordfilters < betterleaks-filters.jsonl > recorded.jsonl
```

```go
package main

import (
	"encoding/json"
	"fmt"
	"io"
	"os"
	"strings"

	"github.com/betterleaks/betterleaks/v2/internal/exprruntime"
	"github.com/betterleaks/betterleaks/v2/internal/tokenizer"
)

type record struct {
	Filter   string            `json:"filter"`
	Secret   string            `json:"secret"`
	Captures map[string]string `json:"captures"`
	Answer   string            `json:"answer"`
	Level    string            `json:"level,omitempty"`
}

func finding(r record) map[string]any {
	match := "key=" + r.Secret
	line := match + ";"
	return map[string]any{
		"secret":               r.Secret,
		"match":                match,
		"line":                 line,
		"rule_id":              "a-rule",
		"description":          "A rule.",
		"confidence":           "low",
		"context":              "",
		"fragment_raw":         "let x\n" + line + "\nend",
		"match_start_idx":      6,
		"match_end_idx":        6 + len(match),
		"match_line_start_idx": 6,
		"match_line_end_idx":   6 + len(line),
		"captures":             r.Captures,
		"entropy":              "1.5",
	}
}

func main() {
	counter, err := tokenizer.New()
	if err != nil {
		panic(err)
	}
	runtime := exprruntime.NewLocal(nil)
	runtime.SetTokenCounterProvider(func() *tokenizer.Counter { return counter })
	decoder := json.NewDecoder(os.Stdin)
	var line strings.Builder
	encoder := json.NewEncoder(&line)
	encoder.SetEscapeHTML(false)
	for {
		var r record
		if err := decoder.Decode(&r); err == io.EOF {
			return
		} else if err != nil {
			panic(err)
		}
		r.Answer, r.Level = "refused", ""
		if program, err := runtime.CompileFilter(r.Filter, nil); err == nil {
			attributes := map[string]string{"path": "src/a.ts"}
			skip, err := runtime.EvalFilter(program, finding(r), attributes)
			r.Answer, r.Level = fmt.Sprint(skip), attributes["confidence"]
			if err != nil {
				r.Answer = "error"
			}
		}
		line.Reset()
		if err := encoder.Encode(r); err != nil {
			panic(err)
		}
		fmt.Print(strings.ReplaceAll(line.String(), "\u200b", `\u200b`))
	}
}
```
