// Package described holds an answer of the API to the API's own description: whoever writes a client
// has nothing else to go by. The suites that ask the API pass every answer through it.
package described

import (
	"encoding/json"
	"fmt"
	"maps"
	"slices"
	"strings"
	"sync"

	"github.com/prabhask5/devbox/internal/api"
)

type object = map[string]any

var read = sync.OnceValue(func() object {
	data, _ := json.Marshal(api.Description())
	var d object
	_ = json.Unmarshal(data, &d)
	return d
})

// Check says where the answer to `method path` is not what the description says of it.
func Check(method, path string, body []byte) error {
	path, _, _ = strings.Cut(strings.Trim(path, "/"), "?")
	op := operation(strings.ToLower(method), strings.Split(path, "/"))
	if op == nil {
		return fmt.Errorf("%s %s is not in the description", method, path)
	}
	good, _ := op["responses"].(object)["200"].(object)
	content, _ := good["content"].(object)
	is, ok := content["application/json"].(object)
	if !ok {
		return nil
	}
	var v any
	if err := json.Unmarshal(body, &v); err != nil {
		return fmt.Errorf("%s %s: %w", method, path, err)
	}
	if wrong := differs(is["schema"].(object), v, ""); wrong != "" {
		return fmt.Errorf("%s %s is not as described: %s", method, path, wrong)
	}
	return nil
}

// operation is the one whose path has the most of its own words in this one.
func operation(method string, path []string) object {
	var best object
	most := -1
	for pattern, ops := range read()["paths"].(object) {
		op, ok := ops.(object)[method].(object)
		parts := strings.Split(strings.TrimPrefix(pattern, "/api/v1/"), "/")
		if !ok || len(parts) != len(path) {
			continue
		}
		words := 0
		for i, p := range parts {
			if strings.HasPrefix(p, "{") {
				continue
			}
			if p != path[i] {
				words = -1
				break
			}
			words++
		}
		if words > most {
			best, most = op, words
		}
	}
	return best
}

func differs(is object, v any, at string) string {
	if ref, ok := is["$ref"].(string); ok {
		return differs(read()["components"].(object)["schemas"].(object)[strings.TrimPrefix(ref, "#/components/schemas/")].(object), v, at)
	}
	if either, ok := is["anyOf"].([]any); ok {
		wrong := ""
		for _, one := range either {
			if wrong = differs(one.(object), v, at); wrong == "" {
				return ""
			}
		}
		return wrong
	}
	switch want, _ := is["type"].(string); want {
	case "null":
		if v != nil {
			return fmt.Sprintf("%s is %T, not null", at, v)
		}
	case "object":
		m, ok := v.(object)
		if !ok {
			return fmt.Sprintf("%s is %T, not an object", at, v)
		}
		props, named := is["properties"].(object)
		more, _ := is["additionalProperties"].(object)
		for _, k := range slices.Sorted(maps.Keys(m)) {
			p, ok := props[k].(object)
			if !ok {
				p, ok = more, more != nil || !named
			}
			if !ok {
				return at + "." + k + " is not described"
			}
			if wrong := differs(p, m[k], at+"."+k); wrong != "" {
				return wrong
			}
		}
		need, _ := is["required"].([]any)
		for _, k := range need {
			if _, ok := m[k.(string)]; !ok {
				return fmt.Sprintf("%s.%s is missing", at, k)
			}
		}
	case "array":
		list, ok := v.([]any)
		if !ok {
			return fmt.Sprintf("%s is %T, not a list", at, v)
		}
		for i, one := range list {
			if wrong := differs(is["items"].(object), one, fmt.Sprintf("%s[%d]", at, i)); wrong != "" {
				return wrong
			}
		}
	case "string":
		text, ok := v.(string)
		if !ok {
			return fmt.Sprintf("%s is %T, not text", at, v)
		}
		if one, ok := is["enum"].([]any); ok && !slices.Contains(one, any(text)) {
			return fmt.Sprintf("%s is %q, none of %v", at, text, one)
		}
	case "integer", "number":
		n, ok := v.(float64)
		if !ok || want == "integer" && n != float64(int64(n)) {
			return fmt.Sprintf("%s is %v, not a number of that kind", at, v)
		}
	case "boolean":
		if _, ok := v.(bool); !ok {
			return fmt.Sprintf("%s is %T, not yes or no", at, v)
		}
	}
	return ""
}
