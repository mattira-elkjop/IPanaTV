package io.github.mattira_elkjop.ipanatv

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import java.security.KeyStore
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Protects the key that everything saved is encrypted with, by a key that never leaves Android's
 * Keystore. Called from Rust.
 */
object Safe {
    private const val NAME = "ipanatv"
    private const val WAY = "AES/GCM/NoPadding"

    private fun find(): SecretKey? = KeyStore.getInstance("AndroidKeyStore").run {
        load(null)
        getKey(NAME, null) as SecretKey?
    }

    private fun make(): SecretKey = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run {
        init(
            KeyGenParameterSpec.Builder(NAME, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        generateKey()
    }

    /** Some devices' Keystore fails now and then, so nothing is decided on one answer. */
    private fun <T : Any> patiently(work: () -> T?): T? {
        repeat(5) {
            try {
                work()?.let { return it }
            } catch (e: KeyPermanentlyInvalidatedException) {
                throw e
            } catch (e: AEADBadTagException) {
                throw e
            } catch (_: Exception) {
            }
            Thread.sleep(100)
        }
        return null
    }

    @JvmStatic
    fun protect(key: ByteArray): ByteArray? = patiently {
        Cipher.getInstance(WAY).run {
            init(Cipher.ENCRYPT_MODE, find() ?: make())
            iv + doFinal(key)
        }
    }

    /** Null if it can't be opened now, and empty if it never can. Only what is certain may be the
     *  latter, because everything saved is given up then. */
    @JvmStatic
    fun unprotect(sealed: ByteArray): ByteArray? {
        if (sealed.size <= 12) return ByteArray(0)
        return try {
            patiently {
                find()?.let { key ->
                    Cipher.getInstance(WAY).run {
                        init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, sealed, 0, 12))
                        doFinal(sealed, 12, sealed.size - 12)
                    }
                }
            }
        } catch (_: KeyPermanentlyInvalidatedException) {
            ByteArray(0)
        } catch (_: AEADBadTagException) {
            ByteArray(0)
        }
    }
}
