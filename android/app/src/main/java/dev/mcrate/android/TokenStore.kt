package dev.mcrate.android

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/// Ключ не экспортируется из Android Keystore. В приватном файле без резервного копирования
/// лежат только случайный IV и шифротекст с меткой целостности, никогда не исходный токен.
internal class TokenStore(context: Context, private val alias: String = "mcrate.soundcloud.v1") {
    private val file = AtomicFile(File(context.noBackupFilesDir, "$alias.bin"))
    private val keys by lazy { KeyStore.getInstance("AndroidKeyStore").apply { load(null) } }

    private fun createKey(): SecretKey {
        val spec = KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256).build()
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run {
            init(spec)
            generateKey()
        }
    }

    fun save(token: String) {
        val key = keys.getKey(alias, null) as? SecretKey ?: createKey()
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key)
        val bytes = token.toByteArray()
        val encrypted = try { cipher.doFinal(bytes) } finally { bytes.fill(0) }
        check(cipher.iv.size == IV_SIZE)
        val stream = file.startWrite()
        try {
            stream.write(cipher.iv)
            stream.write(encrypted)
            file.finishWrite(stream)
        } catch (error: Exception) {
            file.failWrite(stream)
            throw error
        }
    }

    fun load(): String? {
        val data = try { file.readFully() } catch (_: java.io.FileNotFoundException) { return null }
        val key = checkNotNull(keys.getKey(alias, null) as? SecretKey)
        require(data.size > IV_SIZE + 16)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, data, 0, IV_SIZE))
        val bytes = cipher.doFinal(data, IV_SIZE, data.size - IV_SIZE)
        return try { bytes.decodeToString() } finally { bytes.fill(0) }
    }

    fun clear() {
        file.delete()
        keys.deleteEntry(alias)
        check(!file.baseFile.exists())
    }

    private companion object { const val IV_SIZE = 12 }
}
