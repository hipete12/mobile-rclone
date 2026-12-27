package engine

import (
	// Register rclone storage backends compiled into the mobile-rclone binary.
	_ "github.com/rclone/rclone/backend/alias"
	_ "github.com/rclone/rclone/backend/b2"
	_ "github.com/rclone/rclone/backend/box"
	_ "github.com/rclone/rclone/backend/chunker"
	_ "github.com/rclone/rclone/backend/compress"
	_ "github.com/rclone/rclone/backend/crypt"
	_ "github.com/rclone/rclone/backend/drive"
	_ "github.com/rclone/rclone/backend/dropbox"
	_ "github.com/rclone/rclone/backend/ftp"
	_ "github.com/rclone/rclone/backend/http"
	_ "github.com/rclone/rclone/backend/local"
	_ "github.com/rclone/rclone/backend/mega"
	_ "github.com/rclone/rclone/backend/memory"
	_ "github.com/rclone/rclone/backend/onedrive"
	_ "github.com/rclone/rclone/backend/pcloud"
	_ "github.com/rclone/rclone/backend/s3"
	_ "github.com/rclone/rclone/backend/sftp"
	_ "github.com/rclone/rclone/backend/smb"
	_ "github.com/rclone/rclone/backend/union"
	_ "github.com/rclone/rclone/backend/webdav"
)

// BackendFieldSpec describes a configuration parameter for a remote backend type.
type BackendFieldSpec struct {
	Key          string `json:"key"`
	Label        string `json:"label"`
	Required     bool   `json:"required"`
	Secret       bool   `json:"secret"`
	Obscure      bool   `json:"obscure"`
	DefaultValue string `json:"default_value,omitempty"`
	Placeholder  string `json:"placeholder,omitempty"`
}

// BackendTemplate describes a supported rclone remote type and its key UI fields.
type BackendTemplate struct {
	Type        string             `json:"type"`
	DisplayName string             `json:"display_name"`
	Category    string             `json:"category"`
	SupportsOAuth bool             `json:"supports_oauth"`
	Fields      []BackendFieldSpec `json:"fields"`
}

// SupportedBackends returns the catalog of first-class backends for the UI wizard.
// Any other compiled rclone backend type can also be configured via raw key-value options or rclone.conf import.
func SupportedBackends() []BackendTemplate {
	return []BackendTemplate{
		{
			Type:        "s3",
			DisplayName: "S3 / MinIO / R2 / Custom Endpoint",
			Category:    "Object Storage",
			Fields: []BackendFieldSpec{
				{Key: "provider", Label: "Provider", Required: true, DefaultValue: "Other", Placeholder: "AWS, Minio, Cloudflare, Other"},
				{Key: "endpoint", Label: "Custom Endpoint URL", Required: false, Placeholder: "https://s3.example.com:9000"},
				{Key: "region", Label: "Region", Required: false, DefaultValue: "us-east-1", Placeholder: "us-east-1"},
				{Key: "access_key_id", Label: "Access Key ID", Required: true},
				{Key: "secret_access_key", Label: "Secret Access Key", Required: true, Secret: true},
				{Key: "force_path_style", Label: "Force Path Style", Required: false, DefaultValue: "true", Placeholder: "true or false"},
			},
		},
		{
			Type:        "webdav",
			DisplayName: "WebDAV (Nextcloud / OwnCloud / Custom)",
			Category:    "Self-Hosted",
			Fields: []BackendFieldSpec{
				{Key: "url", Label: "WebDAV Endpoint URL", Required: true, Placeholder: "https://cloud.example.com/remote.php/dav/files/user/"},
				{Key: "vendor", Label: "Vendor", Required: false, DefaultValue: "other", Placeholder: "nextcloud, owncloud, other"},
				{Key: "user", Label: "Username", Required: false},
				{Key: "pass", Label: "Password", Required: false, Secret: true, Obscure: true},
			},
		},
		{
			Type:        "sftp",
			DisplayName: "SFTP / SSH Server",
			Category:    "Self-Hosted",
			Fields: []BackendFieldSpec{
				{Key: "host", Label: "Host", Required: true, Placeholder: "files.example.com"},
				{Key: "port", Label: "Port", Required: false, DefaultValue: "22"},
				{Key: "user", Label: "Username", Required: true},
				{Key: "pass", Label: "Password", Required: false, Secret: true, Obscure: true},
				{Key: "key_pem", Label: "Private Key PEM (optional)", Required: false, Secret: true},
			},
		},
		{
			Type:        "ftp",
			DisplayName: "FTP / FTPS",
			Category:    "Self-Hosted",
			Fields: []BackendFieldSpec{
				{Key: "host", Label: "Host", Required: true, Placeholder: "ftp.example.com"},
				{Key: "port", Label: "Port", Required: false, DefaultValue: "21"},
				{Key: "user", Label: "Username", Required: true},
				{Key: "pass", Label: "Password", Required: false, Secret: true, Obscure: true},
				{Key: "explicit_tls", Label: "Explicit TLS", Required: false, DefaultValue: "true"},
			},
		},
		{
			Type:        "smb",
			DisplayName: "SMB / CIFS Network Share",
			Category:    "Self-Hosted",
			Fields: []BackendFieldSpec{
				{Key: "host", Label: "Server Host / IP", Required: true, Placeholder: "192.168.1.10"},
				{Key: "port", Label: "Port", Required: false, DefaultValue: "445"},
				{Key: "user", Label: "Username", Required: false},
				{Key: "pass", Label: "Password", Required: false, Secret: true, Obscure: true},
			},
		},
		{
			Type:        "http",
			DisplayName: "HTTP Directory Endpoint",
			Category:    "Self-Hosted",
			Fields: []BackendFieldSpec{
				{Key: "url", Label: "Base URL", Required: true, Placeholder: "https://files.example.com/"},
			},
		},
		{
			Type:          "drive",
			DisplayName:   "Google Drive",
			Category:      "Cloud (OAuth2)",
			SupportsOAuth: true,
			Fields: []BackendFieldSpec{
				{Key: "scope", Label: "Scope", Required: false, DefaultValue: "drive"},
				{Key: "client_id", Label: "Custom Client ID (optional)", Required: false},
				{Key: "client_secret", Label: "Custom Client Secret (optional)", Required: false, Secret: true},
				{Key: "token", Label: "OAuth2 Token JSON", Required: false, Secret: true},
			},
		},
		{
			Type:          "onedrive",
			DisplayName:   "Microsoft OneDrive",
			Category:      "Cloud (OAuth2)",
			SupportsOAuth: true,
			Fields: []BackendFieldSpec{
				{Key: "drive_type", Label: "Drive Type", Required: false, DefaultValue: "personal"},
				{Key: "client_id", Label: "Custom Client ID (optional)", Required: false},
				{Key: "client_secret", Label: "Custom Client Secret (optional)", Required: false, Secret: true},
				{Key: "token", Label: "OAuth2 Token JSON", Required: false, Secret: true},
			},
		},
		{
			Type:          "dropbox",
			DisplayName:   "Dropbox",
			Category:      "Cloud (OAuth2)",
			SupportsOAuth: true,
			Fields: []BackendFieldSpec{
				{Key: "client_id", Label: "Custom Client ID (optional)", Required: false},
				{Key: "client_secret", Label: "Custom Client Secret (optional)", Required: false, Secret: true},
				{Key: "token", Label: "OAuth2 Token JSON", Required: false, Secret: true},
			},
		},
		{
			Type:        "b2",
			DisplayName: "Backblaze B2",
			Category:    "Object Storage",
			Fields: []BackendFieldSpec{
				{Key: "account", Label: "Account ID / Application Key ID", Required: true},
				{Key: "key", Label: "Application Key", Required: true, Secret: true},
				{Key: "endpoint", Label: "Custom Endpoint (optional)", Required: false},
			},
		},
		{
			Type:        "crypt",
			DisplayName: "Crypt (Encrypted Wrapper)",
			Category:    "Encryption",
			Fields: []BackendFieldSpec{
				{Key: "remote", Label: "Target Remote:Path", Required: true, Placeholder: "my-s3:bucket/vault"},
				{Key: "filename_encryption", Label: "Filename Encryption", Required: false, DefaultValue: "standard", Placeholder: "standard, obfuscate, off"},
				{Key: "directory_name_encryption", Label: "Encrypt Directory Names", Required: false, DefaultValue: "true"},
				{Key: "password", Label: "Primary Password", Required: true, Secret: true, Obscure: true},
				{Key: "password2", Label: "Salt Password (recommended)", Required: false, Secret: true, Obscure: true},
			},
		},
		{
			Type:        "alias",
			DisplayName: "Alias / Local Path",
			Category:    "Local & Virtual",
			Fields: []BackendFieldSpec{
				{Key: "remote", Label: "Target Path or Remote:Path", Required: true, Placeholder: "/storage/emulated/0"},
			},
		},
		{
			Type:        "memory",
			DisplayName: "In-Memory Scratch Remote",
			Category:    "Local & Virtual",
			Fields:      []BackendFieldSpec{},
		},
	}
}
