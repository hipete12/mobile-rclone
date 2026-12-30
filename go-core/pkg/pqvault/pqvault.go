// Package pqvault provides post-quantum hybrid authenticated encryption for
// mobile-rclone configuration storage and portable encrypted exports.
//
// Cryptographic primitives:
//   - Hybrid KEM: ML-KEM-1024 (NIST FIPS 203, Category 5) + X25519 (RFC 7748)
//   - Key derivation: HKDF-SHA-512 (RFC 5869) with transcript binding
//   - Passphrase KDF: Argon2id (RFC 9106)
//   - AEAD: XChaCha20-Poly1305 (256-bit key -> 128-bit post-quantum security
//     against Grover's algorithm, 192-bit nonce)
package pqvault

import (
	"crypto/ecdh"
	"crypto/hkdf"
	"crypto/mlkem"
	"crypto/rand"
	"crypto/sha512"
	"encoding/base64"
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"math"

	"golang.org/x/crypto/argon2"
	"golang.org/x/crypto/chacha20poly1305"
)

const (
	magicBytes = "MRPQ"
	versionV1  = uint8(1)

	ModeHybridKEM  uint8 = 1
	ModePassphrase uint8 = 2

	mlkem1024CiphertextSize = mlkem.CiphertextSize1024 // 1568 bytes
	x25519KeySize           = 32
	saltSize                = 32
	nonceSize               = chacha20poly1305.NonceSizeX // 24 bytes
	aeadKeySize             = chacha20poly1305.KeySize    // 32 bytes

	hybridHKDFInfo = "mobile-rclone/pqvault/v1/mlkem1024+x25519+xchacha20poly1305"
)

var (
	ErrInvalidEnvelope = errors.New("pqvault: invalid or corrupted vault envelope")
	ErrUnsupportedMode = errors.New("pqvault: unsupported vault mode or version")
	ErrAuthFailed      = errors.New("pqvault: authentication failed (wrong key, wrong passphrase, or tampered data)")
	ErrInvalidParams   = errors.New("pqvault: invalid cryptographic parameters")
)

// Argon2Params configures Argon2id key derivation for passphrase-protected vaults.
type Argon2Params struct {
	MemoryKiB   uint32 `json:"memory_kib"`
	Iterations  uint32 `json:"iterations"`
	Parallelism uint8  `json:"parallelism"`
}

// DefaultArgon2Params returns strong mobile-friendly Argon2id parameters (64 MiB, 3 iters, 4 threads).
func DefaultArgon2Params() Argon2Params {
	return Argon2Params{
		MemoryKiB:   64 * 1024,
		Iterations:  3,
		Parallelism: 4,
	}
}

// KeyPair holds a hybrid post-quantum ML-KEM-1024 + X25519 key pair.
type KeyPair struct {
	mlkemDK  *mlkem.DecapsulationKey1024
	x25519SK *ecdh.PrivateKey
}

// SerializedKeyPair is a JSON-serializable representation of a KeyPair's seeds
// meant to be wrapped at rest by Android Keystore (AES-256-GCM).
type SerializedKeyPair struct {
	Version    uint8  `json:"version"`
	Algorithm  string `json:"algorithm"`
	MLKEMSeed  string `json:"mlkem1024_seed_b64"`
	X25519Seed string `json:"x25519_priv_b64"`
}

// PublicBundle contains only the public encapsulation keys.
type PublicBundle struct {
	MLKEMEncapKey []byte
	X25519PubKey  []byte
}

// GenerateKeyPair creates a fresh ML-KEM-1024 + X25519 hybrid key pair using crypto/rand.
func GenerateKeyPair() (*KeyPair, error) {
	dk, err := mlkem.GenerateKey1024()
	if err != nil {
		return nil, fmt.Errorf("pqvault: generate ML-KEM-1024 key: %w", err)
	}
	sk, err := ecdh.X25519().GenerateKey(rand.Reader)
	if err != nil {
		return nil, fmt.Errorf("pqvault: generate X25519 key: %w", err)
	}
	return &KeyPair{
		mlkemDK:  dk,
		x25519SK: sk,
	}, nil
}

// Public returns the public key material for sealing data to this KeyPair.
func (kp *KeyPair) Public() PublicBundle {
	return PublicBundle{
		MLKEMEncapKey: kp.mlkemDK.EncapsulationKey().Bytes(),
		X25519PubKey:  kp.x25519SK.PublicKey().Bytes(),
	}
}

// MarshalJSONSeed serializes the private key seeds to JSON for secure Keystore wrapping.
func (kp *KeyPair) MarshalJSONSeed() ([]byte, error) {
	mlkemSeed := kp.mlkemDK.Bytes()
	x25519Priv := kp.x25519SK.Bytes()
	defer clear(mlkemSeed)
	defer clear(x25519Priv)

	s := SerializedKeyPair{
		Version:    versionV1,
		Algorithm:  "ML-KEM-1024+X25519",
		MLKEMSeed:  base64.StdEncoding.EncodeToString(mlkemSeed),
		X25519Seed: base64.StdEncoding.EncodeToString(x25519Priv),
	}
	return json.Marshal(s)
}

// UnmarshalKeyPairSeed restores a KeyPair from JSON produced by MarshalJSONSeed.
func UnmarshalKeyPairSeed(data []byte) (*KeyPair, error) {
	var s SerializedKeyPair
	if err := json.Unmarshal(data, &s); err != nil {
		return nil, fmt.Errorf("pqvault: parse keypair seed: %w", err)
	}
	if s.Version != versionV1 {
		return nil, ErrUnsupportedMode
	}
	mlkemSeed, err := base64.StdEncoding.DecodeString(s.MLKEMSeed)
	if err != nil {
		return nil, fmt.Errorf("pqvault: decode ML-KEM seed: %w", err)
	}
	defer clear(mlkemSeed)
	x25519Priv, err := base64.StdEncoding.DecodeString(s.X25519Seed)
	if err != nil {
		return nil, fmt.Errorf("pqvault: decode X25519 seed: %w", err)
	}
	defer clear(x25519Priv)

	dk, err := mlkem.NewDecapsulationKey1024(mlkemSeed)
	if err != nil {
		return nil, fmt.Errorf("pqvault: restore ML-KEM-1024 key: %w", err)
	}
	sk, err := ecdh.X25519().NewPrivateKey(x25519Priv)
	if err != nil {
		return nil, fmt.Errorf("pqvault: restore X25519 key: %w", err)
	}
	return &KeyPair{
		mlkemDK:  dk,
		x25519SK: sk,
	}, nil
}

// SealHybrid encrypts plaintext using ML-KEM-1024 + ephemeral X25519 + HKDF-SHA-512 + XChaCha20-Poly1305.
//
// Binary envelope format:
//   [0..4)    "MRPQ" magic
//   [4]       version (1)
//   [5]       mode (ModeHybridKEM = 1)
//   [6..38)   HKDF salt (32B)
//   [38..70)  ephemeral X25519 public key (32B)
//   [70..1638) ML-KEM-1024 ciphertext (1568B)
//   [1638..1662) XChaCha20-Poly1305 nonce (24B)
//   [1662..)  ciphertext + 16B Poly1305 tag
func SealHybrid(pub PublicBundle, plaintext, aad []byte) ([]byte, error) {
	ek, err := mlkem.NewEncapsulationKey1024(pub.MLKEMEncapKey)
	if err != nil {
		return nil, fmt.Errorf("pqvault: invalid ML-KEM-1024 encapsulation key: %w", err)
	}
	peerX25519, err := ecdh.X25519().NewPublicKey(pub.X25519PubKey)
	if err != nil {
		return nil, fmt.Errorf("pqvault: invalid X25519 public key: %w", err)
	}

	mlkemSS, mlkemCT := ek.Encapsulate()
	defer clear(mlkemSS)

	ephSK, err := ecdh.X25519().GenerateKey(rand.Reader)
	if err != nil {
		return nil, fmt.Errorf("pqvault: generate ephemeral X25519 key: %w", err)
	}
	ecdhSS, err := ephSK.ECDH(peerX25519)
	if err != nil {
		return nil, fmt.Errorf("pqvault: compute X25519 ECDH: %w", err)
	}
	defer clear(ecdhSS)

	salt := make([]byte, saltSize)
	if _, err := io.ReadFull(rand.Reader, salt); err != nil {
		return nil, fmt.Errorf("pqvault: generate salt: %w", err)
	}
	nonce := make([]byte, nonceSize)
	if _, err := io.ReadFull(rand.Reader, nonce); err != nil {
		return nil, fmt.Errorf("pqvault: generate nonce: %w", err)
	}

	ephPub := ephSK.PublicKey().Bytes()

	headerLen := 4 + 1 + 1 + saltSize + x25519KeySize + mlkem1024CiphertextSize + nonceSize
	header := make([]byte, 0, headerLen)
	header = append(header, magicBytes...)
	header = append(header, versionV1, ModeHybridKEM)
	header = append(header, salt...)
	header = append(header, ephPub...)
	header = append(header, mlkemCT...)
	header = append(header, nonce...)

	key, err := deriveHybridKey(mlkemSS, ecdhSS, salt, header)
	if err != nil {
		return nil, err
	}
	defer clear(key)

	aead, err := chacha20poly1305.NewX(key)
	if err != nil {
		return nil, fmt.Errorf("pqvault: init XChaCha20-Poly1305: %w", err)
	}

	authData := buildAuthData(header, aad)
	out := make([]byte, len(header), len(header)+len(plaintext)+aead.Overhead())
	copy(out, header)
	out = aead.Seal(out, nonce, plaintext, authData)
	return out, nil
}

// OpenHybrid decrypts an envelope produced by SealHybrid.
func OpenHybrid(kp *KeyPair, envelope, aad []byte) ([]byte, error) {
	if kp == nil || kp.mlkemDK == nil || kp.x25519SK == nil {
		return nil, ErrInvalidParams
	}
	headerLen := 4 + 1 + 1 + saltSize + x25519KeySize + mlkem1024CiphertextSize + nonceSize
	if len(envelope) < headerLen+chacha20poly1305.Overhead {
		return nil, ErrInvalidEnvelope
	}
	if string(envelope[0:4]) != magicBytes {
		return nil, ErrInvalidEnvelope
	}
	if envelope[4] != versionV1 || envelope[5] != ModeHybridKEM {
		return nil, ErrUnsupportedMode
	}

	off := 6
	salt := envelope[off : off+saltSize]
	off += saltSize
	ephPubBytes := envelope[off : off+x25519KeySize]
	off += x25519KeySize
	mlkemCT := envelope[off : off+mlkem1024CiphertextSize]
	off += mlkem1024CiphertextSize
	nonce := envelope[off : off+nonceSize]
	off += nonceSize
	header := envelope[:off]
	ciphertext := envelope[off:]

	mlkemSS, err := kp.mlkemDK.Decapsulate(mlkemCT)
	if err != nil {
		return nil, ErrAuthFailed
	}
	defer clear(mlkemSS)

	ephPub, err := ecdh.X25519().NewPublicKey(ephPubBytes)
	if err != nil {
		return nil, ErrAuthFailed
	}
	ecdhSS, err := kp.x25519SK.ECDH(ephPub)
	if err != nil {
		return nil, ErrAuthFailed
	}
	defer clear(ecdhSS)

	key, err := deriveHybridKey(mlkemSS, ecdhSS, salt, header)
	if err != nil {
		return nil, err
	}
	defer clear(key)

	aead, err := chacha20poly1305.NewX(key)
	if err != nil {
		return nil, fmt.Errorf("pqvault: init XChaCha20-Poly1305: %w", err)
	}

	authData := buildAuthData(header, aad)
	plaintext, err := aead.Open(nil, nonce, ciphertext, authData)
	if err != nil {
		return nil, ErrAuthFailed
	}
	return plaintext, nil
}

// SealPassphrase encrypts plaintext into a portable passphrase-protected vault
// using Argon2id + XChaCha20-Poly1305 (256-bit key -> 128-bit post-quantum security).
//
// Binary envelope format:
//   [0..4)   "MRPQ"
//   [4]      version (1)
//   [5]      mode (ModePassphrase = 2)
//   [6..10)  Argon2id memory KiB (uint32 BE)
//   [10..14) Argon2id iterations (uint32 BE)
//   [14]     Argon2id parallelism (uint8)
//   [15..47) salt (32B)
//   [47..71) XChaCha20-Poly1305 nonce (24B)
//   [71..)   ciphertext + 16B Poly1305 tag
func SealPassphrase(passphrase string, plaintext, aad []byte, params *Argon2Params) ([]byte, error) {
	if passphrase == "" {
		return nil, ErrInvalidParams
	}
	p := DefaultArgon2Params()
	if params != nil {
		p = *params
	}
	if p.MemoryKiB < 1024 || p.Iterations < 1 || p.Parallelism < 1 {
		return nil, ErrInvalidParams
	}

	salt := make([]byte, saltSize)
	if _, err := io.ReadFull(rand.Reader, salt); err != nil {
		return nil, fmt.Errorf("pqvault: generate salt: %w", err)
	}
	nonce := make([]byte, nonceSize)
	if _, err := io.ReadFull(rand.Reader, nonce); err != nil {
		return nil, fmt.Errorf("pqvault: generate nonce: %w", err)
	}

	key := argon2.IDKey([]byte(passphrase), salt, p.Iterations, p.MemoryKiB, p.Parallelism, aeadKeySize)
	defer clear(key)

	headerLen := 4 + 1 + 1 + 4 + 4 + 1 + saltSize + nonceSize
	header := make([]byte, headerLen)
	copy(header[0:4], magicBytes)
	header[4] = versionV1
	header[5] = ModePassphrase
	binary.BigEndian.PutUint32(header[6:10], p.MemoryKiB)
	binary.BigEndian.PutUint32(header[10:14], p.Iterations)
	header[14] = p.Parallelism
	copy(header[15:15+saltSize], salt)
	copy(header[15+saltSize:], nonce)

	aead, err := chacha20poly1305.NewX(key)
	if err != nil {
		return nil, fmt.Errorf("pqvault: init XChaCha20-Poly1305: %w", err)
	}

	authData := buildAuthData(header, aad)
	out := make([]byte, len(header), len(header)+len(plaintext)+aead.Overhead())
	copy(out, header)
	out = aead.Seal(out, nonce, plaintext, authData)
	return out, nil
}

// OpenPassphrase decrypts an envelope produced by SealPassphrase.
func OpenPassphrase(passphrase string, envelope, aad []byte) ([]byte, error) {
	if passphrase == "" {
		return nil, ErrInvalidParams
	}
	headerLen := 4 + 1 + 1 + 4 + 4 + 1 + saltSize + nonceSize
	if len(envelope) < headerLen+chacha20poly1305.Overhead {
		return nil, ErrInvalidEnvelope
	}
	if string(envelope[0:4]) != magicBytes {
		return nil, ErrInvalidEnvelope
	}
	if envelope[4] != versionV1 || envelope[5] != ModePassphrase {
		return nil, ErrUnsupportedMode
	}

	memKiB := binary.BigEndian.Uint32(envelope[6:10])
	iters := binary.BigEndian.Uint32(envelope[10:14])
	parallelism := envelope[14]
	// A phone has not much more memory to give. The app itself uses 64 MiB.
	if memKiB < 1024 || memKiB > 256*1024 || iters < 1 || iters > 64 || parallelism < 1 {
		return nil, ErrInvalidEnvelope
	}

	salt := envelope[15 : 15+saltSize]
	nonce := envelope[15+saltSize : headerLen]
	header := envelope[:headerLen]
	ciphertext := envelope[headerLen:]

	key := argon2.IDKey([]byte(passphrase), salt, iters, memKiB, parallelism, aeadKeySize)
	defer clear(key)

	aead, err := chacha20poly1305.NewX(key)
	if err != nil {
		return nil, fmt.Errorf("pqvault: init XChaCha20-Poly1305: %w", err)
	}

	authData := buildAuthData(header, aad)
	plaintext, err := aead.Open(nil, nonce, ciphertext, authData)
	if err != nil {
		return nil, ErrAuthFailed
	}
	return plaintext, nil
}

// GenerateCryptSecret returns a CSPRNG secret with at least `bits` bits of entropy
// (recommended: 256 or 512 bits for post-quantum margin with rclone crypt).
func GenerateCryptSecret(bits int) (string, error) {
	if bits < 128 || bits > 2048 || bits%8 != 0 {
		return "", ErrInvalidParams
	}
	buf := make([]byte, bits/8)
	if _, err := io.ReadFull(rand.Reader, buf); err != nil {
		return "", fmt.Errorf("pqvault: crypto/rand failed: %w", err)
	}
	defer clear(buf)
	return base64.RawURLEncoding.EncodeToString(buf), nil
}

// EstimatePasswordEntropyBits returns a conservative Shannon-pool entropy estimate in bits.
func EstimatePasswordEntropyBits(pw string) float64 {
	if len(pw) == 0 {
		return 0
	}
	var hasLower, hasUpper, hasDigit, hasSymbol bool
	for _, r := range pw {
		switch {
		case r >= 'a' && r <= 'z':
			hasLower = true
		case r >= 'A' && r <= 'Z':
			hasUpper = true
		case r >= '0' && r <= '9':
			hasDigit = true
		default:
			hasSymbol = true
		}
	}
	pool := 0
	if hasLower {
		pool += 26
	}
	if hasUpper {
		pool += 26
	}
	if hasDigit {
		pool += 10
	}
	if hasSymbol {
		pool += 33
	}
	if pool == 0 {
		return 0
	}
	return float64(len(pw)) * math.Log2(float64(pool))
}

func deriveHybridKey(mlkemSS, ecdhSS, salt, header []byte) ([]byte, error) {
	ikm := make([]byte, 0, len(mlkemSS)+len(ecdhSS))
	ikm = append(ikm, mlkemSS...)
	ikm = append(ikm, ecdhSS...)
	defer clear(ikm)

	h := sha512.Sum512(header)
	info := make([]byte, 0, len(hybridHKDFInfo)+len(h))
	info = append(info, hybridHKDFInfo...)
	info = append(info, h[:]...)

	key, err := hkdf.Key(sha512.New, ikm, salt, string(info), aeadKeySize)
	if err != nil {
		return nil, fmt.Errorf("pqvault: HKDF-SHA-512 failed: %w", err)
	}
	return key, nil
}

func buildAuthData(header, aad []byte) []byte {
	out := make([]byte, 0, len(header)+4+len(aad))
	out = append(out, header...)
	var lenBuf [4]byte
	binary.BigEndian.PutUint32(lenBuf[:], uint32(len(aad)))
	out = append(out, lenBuf[:]...)
	out = append(out, aad...)
	return out
}
