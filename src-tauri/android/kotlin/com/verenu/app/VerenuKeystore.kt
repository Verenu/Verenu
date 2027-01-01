package com.verenu.app

import android.content.Context
import android.content.SharedPreferences
import android.util.Log
import androidx.security.crypto.EncryptedSharedPreferences
import androidx.security.crypto.MasterKey
import java.util.Locale
import java.security.SecureRandom
import java.security.KeyStore
import java.util.UUID

internal fun writeCredentialWithConsent(key: String, hasConsent: () -> Boolean, write: () -> Unit) {
    synchronized(VerenuKeystore.consentLock) {
        check(key.isEmpty() || hasConsent()) { "consent_required" }
        write()
    }
}

class VerenuKeystore(appContext: Context) {
    private val applicationContext = appContext.applicationContext
    companion object {
        const val TAG = "VerenuKeystore"
        const val PREFS_FILE = "verenu_secrets"
        const val MAX_CREDENTIAL_BYTES = 16 * 1024
        private val legalIdentityLock = Any()
        val consentLock = Any()

        val KNOWN_PROVIDERS = listOf("groq", "openai", "google", "assemblyai")

        private const val GITHUB_LOGIN = "github_login"

        /**
         * The names the GitHub login may use. It is no provider: it is not in [KNOWN_PROVIDERS],
         * so [readAll] and [pushAll] never hand it on.
         */
        fun isGithubLoginName(name: String): Boolean = name == GITHUB_LOGIN || name == "${GITHUB_LOGIN}_check"

        fun keyFor(provider: String): String =
            "api_key_" + provider.trim().lowercase(Locale.ROOT)
    }

    private val masterKey: MasterKey
    private val prefs: SharedPreferences

    init {
      try {
        masterKey = MasterKey.Builder(applicationContext)
            .setKeyScheme(MasterKey.KeyScheme.AES256_GCM)
            .build()
        prefs = EncryptedSharedPreferences.create(
            applicationContext,
            PREFS_FILE,
            masterKey,
            EncryptedSharedPreferences.PrefKeyEncryptionScheme.AES256_SIV,
            EncryptedSharedPreferences.PrefValueEncryptionScheme.AES256_GCM,
        )
      } catch (e: Exception) {
        Log.e(TAG, "Android Keystore unavailable; refusing plaintext fallback", e)
        throw IllegalStateException("Device credential storage is unavailable", e)
      }
    }

    fun save(provider: String, key: String) {
        val normalizedProvider = provider.trim().lowercase(Locale.ROOT)
        check(KNOWN_PROVIDERS.contains(normalizedProvider)) { "Unknown provider" }
        check(key.toByteArray(Charsets.UTF_8).size <= MAX_CREDENTIAL_BYTES) {
            "Credential is too large"
        }
        val name = keyFor(normalizedProvider)
        val persisted = if (key.isEmpty()) {
            prefs.edit().remove(name).commit()
        } else {
            prefs.edit().putString(name, key).commit()
        }
        check(persisted) { "Could not persist credential for $provider" }
    }

    fun read(provider: String): String = prefs.getString(keyFor(provider), "") ?: ""

    fun has(provider: String): Boolean = read(provider).isNotEmpty()

    fun legalIdentity(): Pair<String, String> = synchronized(legalIdentityLock) {
        val oldId = prefs.getString("legal_install_id", null)
        val oldSecret = prefs.getString("legal_install_secret", null)
        if (oldId != null && oldSecret != null) return@synchronized Pair(oldId, oldSecret)
        check(oldId == null && oldSecret == null) { "Incomplete installation identity" }
        val id = UUID.randomUUID().toString()
        val bytes = ByteArray(32).also { SecureRandom().nextBytes(it) }
        val secret = bytes.joinToString("") { "%02x".format(it.toInt() and 0xff) }
        check(prefs.edit().putString("legal_install_id", id).putString("legal_install_secret", secret).commit())
        Pair(id, secret)
    }

    fun deleteProviderCredentials() {
        val editor = prefs.edit()
        for (key in prefs.all.keys) {
            if (key != "legal_install_id" && key != "legal_install_secret") editor.remove(key)
        }
        check(editor.commit()) { "Could not remove credentials" }
    }

    fun deleteLegalIdentity() = synchronized(legalIdentityLock) {
        check(prefs.edit().clear().commit()) {
            "Could not remove installation identity"
        }
        check(applicationContext.deleteSharedPreferences(PREFS_FILE)) { "Could not remove secure preferences" }
        val store = KeyStore.getInstance("AndroidKeyStore")
        store.load(null)
        store.deleteEntry(MasterKey.DEFAULT_MASTER_KEY_ALIAS)
    }

    /** Only for Rust, through [VerenuSecurityPlugin]. Null means that nothing is saved. */
    fun readGithubLogin(name: String): String? {
        check(isGithubLoginName(name)) { "Unknown name" }
        return prefs.getString(name, null)
    }

    fun saveGithubLogin(name: String, value: String) {
        check(isGithubLoginName(name)) { "Unknown name" }
        check(value.length <= MAX_CREDENTIAL_BYTES) { "Too large" }
        check(prefs.edit().putString(name, value).commit()) { "Could not save" }
    }

    fun deleteGithubLogin(name: String) {
        check(isGithubLoginName(name)) { "Unknown name" }
        check(prefs.edit().remove(name).commit()) { "Could not remove" }
    }

    fun readAll(): Map<String, String> =
        KNOWN_PROVIDERS.associateWith(::read).filterValues { it.isNotEmpty() }

    fun delete(provider: String) {
        check(prefs.edit().remove(keyFor(provider)).commit()) {
            "Could not remove credential for $provider"
        }
    }

    fun pushAll(bridge: VerenuBridge) {
        for (provider in KNOWN_PROVIDERS) {
            val key = read(provider)
            bridge.pushCredential(provider, key)
        }
    }
}
