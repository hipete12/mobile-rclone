package engine

import (
	"path/filepath"
	"testing"

	"github.com/rclone/rclone/fs/config/obscure"
)

func hasOption(opts []BackendOptionSpec, name string) (BackendOptionSpec, bool) {
	for _, o := range opts {
		if o.Name == name {
			return o, true
		}
	}
	return BackendOptionSpec{}, false
}

func TestGetBackendSchemaProviderSpecificOptions(t *testing.T) {
	// S3 with AWS vs Minio vs Cloudflare should expose provider_key="provider" and tailor options/examples.
	awsSchema, err := GetBackendSchema("s3", "AWS")
	if err != nil {
		t.Fatalf("GetBackendSchema(s3, AWS): %v", err)
	}
	if awsSchema.ProviderKey != "provider" {
		t.Fatalf("expected provider_key=provider for s3, got %q", awsSchema.ProviderKey)
	}
	provOpt, ok := hasOption(awsSchema.BasicOptions, "provider")
	if !ok || len(provOpt.Examples) < 5 {
		t.Fatalf("expected s3 provider dropdown examples, got ok=%v len=%d", ok, len(provOpt.Examples))
	}
	awsRegion, ok := hasOption(awsSchema.BasicOptions, "region")
	if !ok || len(awsRegion.Examples) == 0 {
		t.Fatalf("expected AWS region examples")
	}

	minioSchema, err := GetBackendSchema("s3", "Minio")
	if err != nil {
		t.Fatalf("GetBackendSchema(s3, Minio): %v", err)
	}
	if _, ok := hasOption(minioSchema.BasicOptions, "endpoint"); !ok {
		t.Fatalf("expected endpoint in Minio basic options")
	}
	// AWS-only options like storage_class examples or session_token differ from Minio.
	if len(minioSchema.AdvancedOpts) == 0 {
		t.Fatalf("expected advanced options for s3/Minio")
	}

	// WebDAV exposes provider_key="vendor".
	davSchema, err := GetBackendSchema("webdav", "nextcloud")
	if err != nil {
		t.Fatalf("GetBackendSchema(webdav, nextcloud): %v", err)
	}
	if davSchema.ProviderKey != "vendor" {
		t.Fatalf("expected provider_key=vendor for webdav, got %q", davSchema.ProviderKey)
	}
	if passOpt, ok := hasOption(davSchema.BasicOptions, "pass"); !ok || !passOpt.IsPassword {
		t.Fatalf("expected webdav pass to be marked IsPassword: ok=%v opt=%+v", ok, passOpt)
	}

	// Google Drive exposes scope dropdown examples + token field + advanced options like root_folder_id / team_drive.
	driveSchema, err := GetBackendSchema("drive", "")
	if err != nil {
		t.Fatalf("GetBackendSchema(drive): %v", err)
	}
	if scopeOpt, ok := hasOption(driveSchema.BasicOptions, "scope"); !ok || len(scopeOpt.Examples) == 0 {
		t.Fatalf("expected drive scope examples")
	}
	if _, ok := hasOption(driveSchema.BasicOptions, "token"); !ok {
		t.Fatalf("expected drive token option in basic options")
	}
	allDrive := append(append([]BackendOptionSpec{}, driveSchema.BasicOptions...), driveSchema.AdvancedOpts...)
	if _, ok := hasOption(allDrive, "root_folder_id"); !ok {
		t.Fatalf("expected root_folder_id in drive schema")
	}

	// Crypt exposes filename_encryption examples and password/password2 as IsPassword.
	cryptSchema, err := GetBackendSchema("crypt", "")
	if err != nil {
		t.Fatalf("GetBackendSchema(crypt): %v", err)
	}
	if fnOpt, ok := hasOption(cryptSchema.BasicOptions, "filename_encryption"); !ok || len(fnOpt.Examples) < 3 {
		t.Fatalf("expected crypt filename_encryption choices, got ok=%v len=%d", ok, len(fnOpt.Examples))
	}
	if pwOpt, ok := hasOption(cryptSchema.BasicOptions, "password"); !ok || !pwOpt.IsPassword {
		t.Fatalf("expected crypt password to be IsPassword")
	}

	// Unknown backend returns clean error.
	if _, err := GetBackendSchema("nonexistent_backend", ""); err == nil {
		t.Fatalf("expected error for unknown backend")
	}
}

func TestValidateRemoteParamsChecksTypesUnknownKeysAndAutoObscure(t *testing.T) {
	// Valid custom MinIO S3 endpoint config passes cleanly.
	validRes, err := ValidateRemoteParams("s3", map[string]string{
		"provider":          "Minio",
		"endpoint":          "http://127.0.0.1:9000",
		"access_key_id":     "minioadmin",
		"secret_access_key": "miniosecret",
		"force_path_style":  "true",
		"chunk_size":        "16M",
	})
	if err != nil {
		t.Fatalf("ValidateRemoteParams valid s3: %v", err)
	}
	if !validRes.Valid || len(validRes.UnknownKeys) != 0 || len(validRes.FieldErrors) != 0 {
		t.Fatalf("expected clean validation for valid s3, got %+v", validRes)
	}

	// Invalid bool, invalid SizeSuffix, and typo unknown key are flagged.
	badRes, err := ValidateRemoteParams("s3", map[string]string{
		"provider":         "Minio",
		"force_path_style": "not-a-bool",
		"chunk_size":       "not-a-size",
		"endpont":          "http://127.0.0.1:9000",
	})
	if err != nil {
		t.Fatalf("ValidateRemoteParams bad s3: %v", err)
	}
	if badRes.Valid {
		t.Fatalf("expected Valid=false for bad s3 types, got %+v", badRes)
	}
	if _, hasBoolErr := badRes.FieldErrors["force_path_style"]; !hasBoolErr {
		t.Fatalf("expected field error on force_path_style: %+v", badRes.FieldErrors)
	}
	if _, hasSizeErr := badRes.FieldErrors["chunk_size"]; !hasSizeErr {
		t.Fatalf("expected field error on chunk_size: %+v", badRes.FieldErrors)
	}
	if len(badRes.UnknownKeys) != 1 || badRes.UnknownKeys[0] != "endpont" {
		t.Fatalf("expected unknown key 'endpont', got %+v", badRes.UnknownKeys)
	}

	// WebDAV URL validation and automatic IsPassword detection.
	davRes, err := ValidateRemoteParams("webdav", map[string]string{
		"url":  "ftp://bad-scheme.local",
		"pass": "plain-secret",
	})
	if err != nil {
		t.Fatalf("ValidateRemoteParams webdav: %v", err)
	}
	if davRes.Valid || davRes.FieldErrors["url"] == "" {
		t.Fatalf("expected URL error on webdav, got %+v", davRes)
	}
	if len(davRes.ObscureKeys) != 1 || davRes.ObscureKeys[0] != "pass" {
		t.Fatalf("expected pass in ObscureKeys, got %+v", davRes.ObscureKeys)
	}

	// Saving an SFTP remote with "pass" without manually specifying obscureKeys still auto-obscures it!
	dir := t.TempDir()
	eng, _, err := NewEngine(filepath.Join(dir, "vault.pq"), nil, filepath.Join(dir, "local"))
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = eng.Close() }()

	if err := eng.CreateOrUpdateRemote("my-sftp", "sftp", map[string]string{
		"host": "sftp.example.internal",
		"user": "bob",
		"pass": "plaintext-sftp-password",
	}, nil); err != nil {
		t.Fatalf("CreateOrUpdateRemote sftp: %v", err)
	}
	cfg, err := eng.GetRemoteConfig("my-sftp", false)
	if err != nil {
		t.Fatal(err)
	}
	if cfg["pass"] == "plaintext-sftp-password" {
		t.Fatalf("expected sftp pass to be automatically obscured via fs.Registry")
	}
	revealed, err := obscure.Reveal(cfg["pass"])
	if err != nil || revealed != "plaintext-sftp-password" {
		t.Fatalf("revealed sftp pass mismatch: got %q err=%v", revealed, err)
	}
}
