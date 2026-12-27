package pqvault

import (
	"bytes"
	"errors"
	"strings"
	"testing"
)

func TestHybridKEMRoundTripAndSeedPersistence(t *testing.T) {
	kp, err := GenerateKeyPair()
	if err != nil {
		t.Fatalf("GenerateKeyPair: %v", err)
	}

	seedJSON, err := kp.MarshalJSONSeed()
	if err != nil {
		t.Fatalf("MarshalJSONSeed: %v", err)
	}

	restored, err := UnmarshalKeyPairSeed(seedJSON)
	if err != nil {
		t.Fatalf("UnmarshalKeyPairSeed: %v", err)
	}

	plaintext := []byte("[my-s3]\ntype = s3\nendpoint = https://s3.custom.local:9000\naccess_key_id = AKIA...\n")
	aad := []byte("mobile-rclone:rclone.conf")

	env, err := SealHybrid(kp.Public(), plaintext, aad)
	if err != nil {
		t.Fatalf("SealHybrid: %v", err)
	}

	got, err := OpenHybrid(restored, env, aad)
	if err != nil {
		t.Fatalf("OpenHybrid: %v", err)
	}
	if !bytes.Equal(got, plaintext) {
		t.Fatalf("plaintext mismatch: got %q, want %q", got, plaintext)
	}
}

func TestHybridKEMTamperAndWrongKeyDetection(t *testing.T) {
	kp1, err := GenerateKeyPair()
	if err != nil {
		t.Fatalf("GenerateKeyPair 1: %v", err)
	}
	kp2, err := GenerateKeyPair()
	if err != nil {
		t.Fatalf("GenerateKeyPair 2: %v", err)
	}

	plaintext := []byte("super-secret-rclone-config-payload")
	aad := []byte("device-vault")

	env, err := SealHybrid(kp1.Public(), plaintext, aad)
	if err != nil {
		t.Fatalf("SealHybrid: %v", err)
	}

	// Wrong keypair must fail.
	if _, err := OpenHybrid(kp2, env, aad); !errors.Is(err, ErrAuthFailed) {
		t.Fatalf("expected ErrAuthFailed with wrong keypair, got %v", err)
	}

	// Wrong AAD must fail.
	if _, err := OpenHybrid(kp1, env, []byte("wrong-aad")); !errors.Is(err, ErrAuthFailed) {
		t.Fatalf("expected ErrAuthFailed with wrong AAD, got %v", err)
	}

	// Tampering ML-KEM ciphertext, ephemeral X25519 pubkey, salt, nonce, or payload must fail.
	tamperOffsets := []int{
		10,   // salt
		50,   // ephemeral X25519 pubkey
		200,  // ML-KEM-1024 ciphertext
		1645, // nonce
		len(env) - 5,
	}
	for _, off := range tamperOffsets {
		corrupted := append([]byte(nil), env...)
		corrupted[off] ^= 0x01
		if _, err := OpenHybrid(kp1, corrupted, aad); err == nil {
			t.Fatalf("expected failure when flipping bit at offset %d", off)
		}
	}

	// Corrupted magic header.
	badMagic := append([]byte(nil), env...)
	badMagic[0] = 'X'
	if _, err := OpenHybrid(kp1, badMagic, aad); !errors.Is(err, ErrInvalidEnvelope) {
		t.Fatalf("expected ErrInvalidEnvelope for bad magic, got %v", err)
	}
}

func TestPassphraseVaultRoundTripAndTamperDetection(t *testing.T) {
	fastParams := &Argon2Params{
		MemoryKiB:   8 * 1024,
		Iterations:  2,
		Parallelism: 2,
	}
	plaintext := []byte("[crypt-remote]\ntype = crypt\nremote = custom-webdav:vault\npassword = obscured\n")
	aad := []byte("export-v1")

	env, err := SealPassphrase("correct horse battery staple pq!", plaintext, aad, fastParams)
	if err != nil {
		t.Fatalf("SealPassphrase: %v", err)
	}

	got, err := OpenPassphrase("correct horse battery staple pq!", env, aad)
	if err != nil {
		t.Fatalf("OpenPassphrase: %v", err)
	}
	if !bytes.Equal(got, plaintext) {
		t.Fatalf("plaintext mismatch: got %q, want %q", got, plaintext)
	}

	if _, err := OpenPassphrase("wrong passphrase", env, aad); !errors.Is(err, ErrAuthFailed) {
		t.Fatalf("expected ErrAuthFailed for wrong passphrase, got %v", err)
	}

	if _, err := OpenPassphrase("correct horse battery staple pq!", env, []byte("other")); !errors.Is(err, ErrAuthFailed) {
		t.Fatalf("expected ErrAuthFailed for wrong AAD, got %v", err)
	}

	// Tamper Argon2 parameters in header (authenticated via header AAD).
	corrupted := append([]byte(nil), env...)
	corrupted[13] ^= 0x01
	if _, err := OpenPassphrase("correct horse battery staple pq!", corrupted, aad); err == nil {
		t.Fatalf("expected failure when tampering Argon2 header params")
	}
}

func TestGenerateCryptSecretAndEntropy(t *testing.T) {
	seen := make(map[string]struct{})
	for i := 0; i < 16; i++ {
		s256, err := GenerateCryptSecret(256)
		if err != nil {
			t.Fatalf("GenerateCryptSecret(256): %v", err)
		}
		if _, exists := seen[s256]; exists {
			t.Fatalf("duplicate CSPRNG secret generated")
		}
		seen[s256] = struct{}{}
		if len(s256) < 42 {
			t.Fatalf("expected >=42 base64url chars for 256-bit secret, got %d", len(s256))
		}
		if strings.ContainsAny(s256, "=+/\n") {
			t.Fatalf("unexpected non-URL-safe characters in %q", s256)
		}
		if est := EstimatePasswordEntropyBits(s256); est < 200 {
			t.Fatalf("expected high entropy estimate, got %.1f", est)
		}
	}

	s512, err := GenerateCryptSecret(512)
	if err != nil {
		t.Fatalf("GenerateCryptSecret(512): %v", err)
	}
	if len(s512) < 84 {
		t.Fatalf("expected >=84 chars for 512-bit secret, got %d", len(s512))
	}

	if _, err := GenerateCryptSecret(64); !errors.Is(err, ErrInvalidParams) {
		t.Fatalf("expected ErrInvalidParams for weak 64-bit secret, got %v", err)
	}
	if EstimatePasswordEntropyBits("password") > 50 {
		t.Fatalf("weak password should have low entropy estimate")
	}
}
