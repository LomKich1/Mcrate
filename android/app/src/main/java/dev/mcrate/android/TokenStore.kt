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
    private val likes = AtomicFile(File(context.noBackupFilesDir, "$alias.likes.bin"))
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
        likes.delete()
        write(file, token)
    }

    fun saveLikes(text: String) = write(likes, text)
    fun loadLikes(): String? = read(likes)
    fun clearLikes() = likes.delete()

    // Случайный IV сохранённого входа привязывает снимок к конкретной сессии даже при замене файла кэша.
    private fun Cipher.bindSession() {
        val saved = file.readFully()
        require(saved.size > IV_SIZE + 16)
        updateAAD(LIKES_TAG)
        updateAAD(saved, 0, IV_SIZE)
    }

    private fun write(target: AtomicFile, text: String) {
        val key = keys.getKey(alias, null) as? SecretKey ?: createKey()
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key)
        if (target === likes) cipher.bindSession()
        val bytes = text.toByteArray()
        val encrypted = try { cipher.doFinal(bytes) } finally { bytes.fill(0) }
        check(cipher.iv.size == IV_SIZE)
        val stream = target.startWrite()
        try {
            stream.write(cipher.iv)
            stream.write(encrypted)
            target.finishWrite(stream)
        } catch (error: Exception) {
            target.failWrite(stream)
            throw error
        }
    }

    fun load(): String? = read(file)

    private fun read(target: AtomicFile): String? {
        val data = try { target.readFully() } catch (_: java.io.FileNotFoundException) { return null }
        val key = checkNotNull(keys.getKey(alias, null) as? SecretKey)
        require(data.size > IV_SIZE + 16)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, data, 0, IV_SIZE))
        if (target === likes) cipher.bindSession()
        val bytes = cipher.doFinal(data, IV_SIZE, data.size - IV_SIZE)
        return try { bytes.decodeToString() } finally { bytes.fill(0) }
    }

    fun clear() {
        likes.delete()
        file.delete()
        keys.deleteEntry(alias)
        check(!file.baseFile.exists() && !likes.baseFile.exists())
    }

    private companion object {
        const val IV_SIZE = 12
        // Разные назначения одного ключа: снимок нельзя подставить вместо файла входа.
        val LIKES_TAG = "mcrate.likes.v1".toByteArray()
    }
}
