package engine

import (
	"fmt"
	"net/url"
	"sort"
	"strings"

	"github.com/rclone/rclone/fs"
	"github.com/rclone/rclone/fs/config/obscure"
)

// BackendOptionExample represents a suggested or exclusive dropdown choice for an rclone option.
type BackendOptionExample struct {
	Value string `json:"value"`
	Help  string `json:"help,omitempty"`
}

// BackendOptionSpec describes a single accepted configuration variable for a backend,
// extracted directly from rclone's compiled fs.Registry.
type BackendOptionSpec struct {
	Name       string                 `json:"name"`
	Help       string                 `json:"help"`
	Type       string                 `json:"type"`
	Default    string                 `json:"default,omitempty"`
	Required   bool                   `json:"required"`
	IsPassword bool                   `json:"is_password"`
	Sensitive  bool                   `json:"sensitive"`
	Advanced   bool                   `json:"advanced"`
	Exclusive  bool                   `json:"exclusive"`
	Provider   string                 `json:"provider,omitempty"`
	Examples   []BackendOptionExample `json:"examples,omitempty"`
}

// BackendSchema contains the complete provider-filtered set of accepted options for a backend type.
type BackendSchema struct {
	Type          string              `json:"type"`
	Description   string              `json:"description"`
	Provider      string              `json:"provider,omitempty"`
	ProviderKey   string              `json:"provider_key,omitempty"` // "provider" or "vendor" when backend has sub-providers
	BasicOptions  []BackendOptionSpec `json:"basic_options"`
	AdvancedOpts  []BackendOptionSpec `json:"advanced_options"`
}

// ValidationResult reports validation issues for a remote's proposed configuration parameters.
type ValidationResult struct {
	Valid       bool              `json:"valid"`
	UnknownKeys []string          `json:"unknown_keys,omitempty"`
	FieldErrors map[string]string `json:"field_errors,omitempty"`
	Warnings    []string          `json:"warnings,omitempty"`
	ObscureKeys []string          `json:"obscure_keys,omitempty"`
}

// GetBackendSchema queries rclone's live fs.Registry for all accepted options of `remoteType`,
// filtered by `provider` (e.g., "AWS", "Minio", "Cloudflare", "Other" for s3; "nextcloud", "other" for webdav).
func GetBackendSchema(remoteType, provider string) (*BackendSchema, error) {
	remoteType = strings.TrimSpace(remoteType)
	if remoteType == "" {
		return nil, fmt.Errorf("engine: remote type is required")
	}
	reg, err := fs.Find(remoteType)
	if err != nil {
		return nil, fmt.Errorf("engine: unknown backend %q: %w", remoteType, err)
	}

	provider = strings.TrimSpace(provider)
	providerKey := detectProviderKey(reg)

	// Deduplicate by option name while respecting rclone's fs.MatchProvider filter.
	// When a backend defines multiple variants of an option for different providers (e.g. s3 region/endpoint),
	// prefer the variant that matches the active provider.
	byName := make(map[string]BackendOptionSpec)
	order := make([]string, 0, len(reg.Options))

	for i := range reg.Options {
		opt := &reg.Options[i]
		if opt.Hide&fs.OptionHideConfigurator != 0 {
			continue
		}
		if provider != "" && !fs.MatchProvider(opt.Provider, provider) {
			continue
		}

		spec := convertOptionSpec(opt, provider)
		if existing, exists := byName[opt.Name]; exists {
			// Prefer provider-specific match over generic fallback, or merge examples if provider is empty.
			if provider == "" {
				spec.Examples = mergeExamples(existing.Examples, spec.Examples)
				byName[opt.Name] = spec
			} else if opt.Provider != "" && existing.Provider == "" {
				byName[opt.Name] = spec
			}
			continue
		}
		order = append(order, opt.Name)
		byName[opt.Name] = spec
	}

	// Ensure OAuth backends expose "token" in basic options so users can paste/inspect it cleanly.
	if remoteType == "drive" || remoteType == "onedrive" || remoteType == "dropbox" || remoteType == "box" {
		if existing, hasToken := byName["token"]; hasToken {
			existing.Advanced = false
			existing.Sensitive = true
			byName["token"] = existing
		} else {
			order = append(order, "token")
			byName["token"] = BackendOptionSpec{
				Name:      "token",
				Help:      "OAuth2 Access Token as JSON blob.",
				Type:      "string",
				Sensitive: true,
				Advanced:  false,
			}
		}
	}

	basic := make([]BackendOptionSpec, 0)
	advanced := make([]BackendOptionSpec, 0)
	for _, name := range order {
		spec := byName[name]
		if spec.Advanced {
			advanced = append(advanced, spec)
		} else {
			basic = append(basic, spec)
		}
	}

	return &BackendSchema{
		Type:         reg.Name,
		Description:  reg.Description,
		Provider:     provider,
		ProviderKey:  providerKey,
		BasicOptions: basic,
		AdvancedOpts: advanced,
	}, nil
}

// ValidateRemoteParams checks a remote's proposed key-value map against rclone's live fs.Registry schema.
func ValidateRemoteParams(remoteType string, params map[string]string) (*ValidationResult, error) {
	remoteType = strings.TrimSpace(remoteType)
	reg, err := fs.Find(remoteType)
	if err != nil {
		return nil, fmt.Errorf("engine: unknown backend %q: %w", remoteType, err)
	}

	providerKey := detectProviderKey(reg)
	provider := ""
	if providerKey != "" {
		provider = strings.TrimSpace(params[providerKey])
	}

	// Collect all valid options for this backend (both provider-matched and any-provider so we can distinguish
	// "wrong provider" warnings from truly unknown typos).
	matchedOpts := make(map[string]*fs.Option)
	allOpts := make(map[string]*fs.Option)
	for i := range reg.Options {
		opt := &reg.Options[i]
		allOpts[opt.Name] = opt
		if provider == "" || fs.MatchProvider(opt.Provider, provider) {
			if prev, exists := matchedOpts[opt.Name]; !exists || (opt.Provider != "" && prev.Provider == "") {
				matchedOpts[opt.Name] = opt
			}
		}
	}

	res := &ValidationResult{
		Valid:       true,
		FieldErrors: make(map[string]string),
	}

	// Known universal rclone config keys that may not appear in every backend's Options slice.
	universalKeys := map[string]bool{
		"type":        true,
		"description": true,
		"token":       true,
	}

	keys := make([]string, 0, len(params))
	for k := range params {
		keys = append(keys, k)
	}
	sort.Strings(keys)

	for _, k := range keys {
		rawVal := strings.TrimSpace(params[k])
		if k == "type" || rawVal == "" || rawVal == "***" {
			continue
		}

		opt, ok := matchedOpts[k]
		if !ok {
			if anyOpt, existsElsewhere := allOpts[k]; existsElsewhere {
				res.Warnings = append(res.Warnings, fmt.Sprintf(
					"Option %q is normally for provider %q (current: %q)",
					k, anyOpt.Provider, provider,
				))
				opt = anyOpt
			} else if !universalKeys[k] {
				res.UnknownKeys = append(res.UnknownKeys, k)
				res.Warnings = append(res.Warnings, fmt.Sprintf("Unknown option %q for backend %q", k, reg.Name))
				continue
			} else {
				continue
			}
		}

		if opt.IsPassword {
			res.ObscureKeys = append(res.ObscureKeys, k)
		}

		// Validate value type using rclone's own Option.Copy().Set(rawVal) parser (skip password fields
		// which may already be obscured or plaintext).
		if !opt.IsPassword {
			if err := opt.Copy().Set(rawVal); err != nil {
				res.Valid = false
				res.FieldErrors[k] = fmt.Sprintf("Invalid %s value: %v", opt.Type(), err)
				continue
			}
		}

		// Enforce Exclusive choice lists when defined by rclone.
		if opt.Exclusive && len(opt.Examples) > 0 {
			allowed := make([]string, 0, len(opt.Examples))
			found := false
			for _, ex := range opt.Examples {
				if provider != "" && !fs.MatchProvider(ex.Provider, provider) {
					continue
				}
				allowed = append(allowed, ex.Value)
				if ex.Value == rawVal {
					found = true
				}
			}
			if len(allowed) > 0 && !found {
				res.Valid = false
				res.FieldErrors[k] = fmt.Sprintf("Must be one of: %s", strings.Join(allowed, ", "))
			}
		}

		// Extra sanity check on URL fields (webdav/http "url").
		if (k == "url") && rawVal != "" {
			if u, err := url.Parse(rawVal); err != nil || (u.Scheme != "http" && u.Scheme != "https") || u.Host == "" {
				res.Valid = false
				res.FieldErrors[k] = "Must be a valid http:// or https:// URL"
			}
		}
	}

	if len(res.FieldErrors) == 0 {
		res.FieldErrors = nil
	}
	return res, nil
}

// registryPasswordKeys returns all IsPassword option names for remoteType from rclone's fs.Registry.
func registryPasswordKeys(remoteType string) map[string]bool {
	reg, err := fs.Find(strings.TrimSpace(remoteType))
	if err != nil {
		return nil
	}
	out := make(map[string]bool)
	for i := range reg.Options {
		if reg.Options[i].IsPassword {
			out[reg.Options[i].Name] = true
		}
	}
	return out
}

// obscureSecret obscures a plaintext password value using rclone's obscure format.
func obscureSecret(val string) (string, error) {
	return obscure.Obscure(val)
}

func detectProviderKey(reg *fs.RegInfo) string {
	for i := range reg.Options {
		if reg.Options[i].Name == "provider" {
			return "provider"
		}
	}
	for i := range reg.Options {
		if reg.Options[i].Name == "vendor" {
			return "vendor"
		}
	}
	return ""
}

func convertOptionSpec(opt *fs.Option, provider string) BackendOptionSpec {
	help := firstHelpParagraph(opt.Help)
	defStr := ""
	if opt.Default != nil {
		s := opt.String()
		if s != "" && s != "<nil>" {
			defStr = s
		}
	}

	var examples []BackendOptionExample
	for _, ex := range opt.Examples {
		if provider != "" && !fs.MatchProvider(ex.Provider, provider) {
			continue
		}
		examples = append(examples, BackendOptionExample{
			Value: ex.Value,
			Help:  firstHelpLine(ex.Help),
		})
	}

	return BackendOptionSpec{
		Name:       opt.Name,
		Help:       help,
		Type:       opt.Type(),
		Default:    defStr,
		Required:   opt.Required,
		IsPassword: opt.IsPassword,
		Sensitive:  opt.Sensitive || opt.IsPassword,
		Advanced:   opt.Advanced,
		Exclusive:  opt.Exclusive,
		Provider:   opt.Provider,
		Examples:   examples,
	}
}

func mergeExamples(a, b []BackendOptionExample) []BackendOptionExample {
	seen := make(map[string]bool, len(a)+len(b))
	out := make([]BackendOptionExample, 0, len(a)+len(b))
	for _, ex := range a {
		if !seen[ex.Value] {
			seen[ex.Value] = true
			out = append(out, ex)
		}
	}
	for _, ex := range b {
		if !seen[ex.Value] {
			seen[ex.Value] = true
			out = append(out, ex)
		}
	}
	return out
}

func firstHelpLine(s string) string {
	s = strings.TrimSpace(s)
	if idx := strings.IndexByte(s, '\n'); idx >= 0 {
		return strings.TrimSpace(s[:idx])
	}
	return s
}

func firstHelpParagraph(s string) string {
	s = strings.TrimSpace(s)
	if idx := strings.Index(s, "\n\n"); idx >= 0 {
		s = s[:idx]
	}
	// Collapse internal line breaks into single spaces for clean mobile subtitles.
	lines := strings.Split(s, "\n")
	for i := range lines {
		lines[i] = strings.TrimSpace(lines[i])
	}
	joined := strings.Join(lines, " ")
	if len(joined) > 220 {
		return joined[:217] + "..."
	}
	return joined
}
