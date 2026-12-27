package app.mailtidy.android

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.core.content.edit
import app.mailtidy.android.engine.SignIns
import java.security.GeneralSecurityException
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Tokens and app passwords, encrypted with a key that never leaves Android's Keystore. The Rust side
 * asks for one when it connects. A sign-in that can't be read any more is removed, and the account
 * then asks the person to sign in again.
 */
class KeystoreSignIns(context: Context) : SignIns {
    private val saved = context.getSharedPreferences("sign-ins", Context.MODE_PRIVATE)

    override fun put(account: String, secret: String) {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, key())
        // Bound to its account, so that one entry can't be passed off as another's.
        cipher.updateAAD(account.encodeToByteArray())
        val hidden = cipher.doFinal(secret.encodeToByteArray())
        // Written before the account counts as connected.
        saved.edit(commit = true) { putString(account, encoded(cipher.iv) + ":" + encoded(hidden)) }
    }

    override fun get(account: String): String? {
        val parts = saved.getString(account, null)?.split(":") ?: return null
        return try {
            val (iv, hidden) = parts.map { Base64.decode(it, Base64.NO_WRAP) }
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(TAG_BITS, iv))
            cipher.updateAAD(account.encodeToByteArray())
            cipher.doFinal(hidden).decodeToString()
        } catch (_: GeneralSecurityException) {
            unreadable(account)
        } catch (_: IllegalArgumentException) {
            unreadable(account)
        } catch (_: IndexOutOfBoundsException) {
            unreadable(account)
        }
    }

    override fun remove(account: String) = saved.edit(commit = true) { remove(account) }

    private fun unreadable(account: String): String? {
        remove(account)
        return null
    }

    private fun encoded(bytes: ByteArray) = Base64.encodeToString(bytes, Base64.NO_WRAP)

    private fun key(): SecretKey {
        val store = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        (store.getKey(KEY, null) as? SecretKey)?.let { return it }
        val maker = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
        maker.init(
            KeyGenParameterSpec.Builder(KEY, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return maker.generateKey()
    }

    private companion object {
        const val KEYSTORE = "AndroidKeyStore"
        const val KEY = "mail-tidy-sign-ins"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val TAG_BITS = 128
    }
}
