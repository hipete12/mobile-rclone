package com.mobilerclone.security

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.io.File
import java.nio.ByteBuffer
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Protects the ML-KEM-1024 + X25519 private keypair seed on disk using an
 * Android Keystore hardware-backed AES-256-GCM wrapping key.
 */
class KeystoreSeedStore(private val context: Context) {
    companion object {
        private const val KEYSTORE_PROVIDER = "AndroidKeyStore"
        private const val KEY_ALIAS = "mobile_rclone_pq_seed_master_v1"
        private const val SEED_FILENAME = "pq_keypair_seed.ks"
        private const val GCM_TAG_BITS = 128
        private const val TRANSFORMATION = "AES/GCM/NoPadding"
    }

    private val seedFile: File
        get() = File(context.noBackupFilesDir, SEED_FILENAME)

    fun loadSeedJsonOrEmpty(): String {
        val file = seedFile
        if (!file.exists()) return ""
        val raw = file.readBytes()
        if (raw.size < 16) return ""
        val buf = ByteBuffer.wrap(raw)
        val ivLen = buf.int
        if (ivLen <= 0 || ivLen > 32 || raw.size < 4 + ivLen + 16) return ""
        val iv = ByteArray(ivLen)
        buf.get(iv)
        val ciphertext = ByteArray(buf.remaining())
        buf.get(ciphertext)

        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.DECRYPT_MODE, getOrCreateSecretKey(), GCMParameterSpec(GCM_TAG_BITS, iv))
        val plain = cipher.doFinal(ciphertext)
        return try {
            String(plain, Charsets.UTF_8)
        } finally {
            plain.fill(0)
        }
    }

    fun saveSeedJson(seedJson: String) {
        val plain = seedJson.toByteArray(Charsets.UTF_8)
        try {
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.ENCRYPT_MODE, getOrCreateSecretKey())
            val iv = cipher.iv
            val ciphertext = cipher.doFinal(plain)

            val out = ByteBuffer.allocate(4 + iv.size + ciphertext.size)
                .putInt(iv.size)
                .put(iv)
                .put(ciphertext)
                .array()

            val target = seedFile
            target.parentFile?.mkdirs()
            val tmp = File(target.parentFile, "$SEED_FILENAME.tmp")
            tmp.writeBytes(out)
            if (!tmp.renameTo(target)) {
                target.writeBytes(out)
                tmp.delete()
            }
        } finally {
            plain.fill(0)
        }
    }

    private fun getOrCreateSecretKey(): SecretKey {
        val ks = KeyStore.getInstance(KEYSTORE_PROVIDER).apply { load(null) }
        val existing = ks.getKey(KEY_ALIAS, null) as? SecretKey
        if (existing != null) return existing

        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE_PROVIDER)
        val spec = KeyGenParameterSpec.Builder(
            KEY_ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        )
            .setKeySize(256)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setRandomizedEncryptionRequired(true)
            .build()
        gen.init(spec)
        return gen.generateKey()
    }
}
