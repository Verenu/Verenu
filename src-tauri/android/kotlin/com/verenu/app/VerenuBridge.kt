package com.verenu.app

import android.content.Context
import android.util.Log
import org.json.JSONObject
import java.io.File
import java.net.HttpURLConnection
import java.net.URL

data class BridgeConnection(val port: Int, val token: String)

data class BridgeOverlay(
    val state: String,
    val visible: Boolean,
    val dictationActive: Boolean,
)

data class BridgePendingInsertion(
    val seq: Long,
    val text: String,
    val ageMs: Long,
)

data class BridgeErrorSnapshot(
    val message: String,
    val ageMs: Long,
)

data class BridgeStateSnapshot(
    val lifecycle: String,
    val dictationActive: Boolean,
    val pillStage: String,
    val audioLevel: Float,
    val audioEnvelope: FloatArray = FloatArray(0),
    val keystorePending: Boolean,
    val lastError: BridgeErrorSnapshot?,
    val overlay: BridgeOverlay,
    val pendingInsertion: BridgePendingInsertion?,
    val targetPackage: String,
    val pillPosition: String = VerenuPillPlacement.DEFAULT_POSITION,
    val pillDockPosition: String = VerenuPillPlacement.DEFAULT_DOCK_POSITION,
    val coverKeyboardMic: Boolean = true,
    val hidePillOffline: Boolean = true,
    val appearanceMode: String = "system",
    val audioMuteRequested: Boolean = false,
    /** The devices whose dictation keeps this one silent, or null. */
    val mutedBy: String? = null,
    val syncMutingEnabled: Boolean = false,
)

class VerenuBridge(appContext: Context) {
    private val appContext: Context = appContext.applicationContext

    companion object {
        const val TAG = "VerenuBridge"
        const val TIMEOUT_MS = 4000
    }

    @Volatile private var cached: BridgeConnection? = null

    fun hasNetworkConsent(): Boolean = request("GET", "/v1/legal-consent")?.optBoolean("allowed", false) == true

    fun invalidate() {
        cached = null
    }

    fun connection(): BridgeConnection? {
        cached?.let { return it }
        val candidates = listOf(
            // Tauri's Android PathPlugin resolves app_data_dir() to the
            // private application data root (Context.dataDir), not files/.
            File(appContext.dataDir, "android_bridge.json"),
            File(appContext.filesDir, "android_bridge.json"),
            File(appContext.dataDir, "files/android_bridge.json"),
        )
        for (file in candidates) {
            try {
                if (!file.exists()) continue
                val json = JSONObject(file.readText())
                val conn = BridgeConnection(json.getInt("port"), json.getString("token"))
                cached = conn
                return conn
            } catch (e: Exception) {
                Log.w(TAG, "cannot read bridge connection file ${file.path}", e)
            }
        }
        return null
    }

    private fun request(
        method: String,
        path: String,
        body: JSONObject? = null,
        timeoutMs: Int = TIMEOUT_MS,
    ): JSONObject? {
        val conn = connection() ?: return null
        var urlConn: HttpURLConnection? = null
        return try {
            urlConn = URL("http://127.0.0.1:${conn.port}$path").openConnection() as HttpURLConnection
            urlConn.requestMethod = method
            urlConn.connectTimeout = timeoutMs
            urlConn.readTimeout = timeoutMs
            urlConn.setRequestProperty("Authorization", "Bearer ${conn.token}")
            if (body != null) {
                val bytes = body.toString().toByteArray(Charsets.UTF_8)
                urlConn.doOutput = true
                urlConn.setRequestProperty("Content-Type", "application/json")
                urlConn.setFixedLengthStreamingMode(bytes.size)
                urlConn.outputStream.use { it.write(bytes) }
            }
            val code = urlConn.responseCode
            if (code == 401 || code == 403) {
                invalidate()
                return null
            }
            val stream = if (code in 200..299) urlConn.inputStream else urlConn.errorStream
            val text = stream?.bufferedReader()?.readText() ?: "{}"
            JSONObject(text)
        } catch (e: Exception) {
            invalidate()
            Log.w(TAG, "$method $path failed", e)
            null
        } finally {
            urlConn?.disconnect()
        }
    }

    fun getState(): BridgeStateSnapshot? {
        val json = request("GET", "/v1/state") ?: return null
        if (!json.optBoolean("ok")) return null
        val overlay = json.optJSONObject("overlay")
        val pending = json.optJSONObject("pendingInsertion")
        return BridgeStateSnapshot(
            lifecycle = json.optString("lifecycle", "unknown"),
            dictationActive = json.optBoolean("dictationActive", false),
            pillStage = json.optString("pillStage", ""),
            audioLevel = json.optDouble("audioLevel", 0.0).toFloat(),
            audioEnvelope = json.optJSONArray("audioEnvelope")?.let { array ->
                FloatArray(array.length()) { array.optDouble(it, 0.0).toFloat() }
            } ?: FloatArray(0),
            keystorePending = json.optBoolean("keystorePending", false),
            lastError = json.optJSONObject("lastError")?.let { error ->
                BridgeErrorSnapshot(
                    message = error.optString("message", "Something went wrong"),
                    ageMs = error.optLong("ageMs", 0L),
                )
            },
            targetPackage = json.optString("targetPackage", ""),
            pillPosition = VerenuPillPlacement.sanitizePosition(json.optString("pillPosition")),
            pillDockPosition = VerenuPillPlacement.sanitizeDockPosition(json.optString("pillDockPosition")),
            coverKeyboardMic = json.optBoolean("coverKeyboardMic", true),
            hidePillOffline = json.optBoolean("hidePillOffline", true),
            appearanceMode = json.optString("appearanceMode", "system"),
            audioMuteRequested = json.optBoolean("audioMuteRequested", false),
            mutedBy = if (json.isNull("mutedBy")) null else json.optString("mutedBy").ifBlank { null },
            syncMutingEnabled = json.optBoolean("syncMutingEnabled", false),
            overlay = BridgeOverlay(
                state = overlay?.optString("state", "hidden") ?: "hidden",
                visible = overlay?.optBoolean("visible", false) ?: false,
                dictationActive = overlay?.optBoolean("dictationActive", false) ?: false,
            ),
            pendingInsertion = if (pending != null) BridgePendingInsertion(
                seq = pending.optLong("seq", 0L),
                text = pending.optString("text", ""),
                ageMs = pending.optLong("ageMs", 0L),
            ) else null,
        )
    }

    /** [cover] also switches "on the keyboard's mic button", or leaves it alone when null. */
    fun savePillPosition(target: String, position: String, cover: Boolean? = null): Boolean =
        request(
            "POST",
            "/v1/pill/position",
            JSONObject().put("target", target).put("value", position).apply { cover?.let { put("cover", it) } },
        )?.optBoolean("ok") == true

    fun postFocus(keyboardVisible: Boolean, hasEditableFocus: Boolean): JSONObject? =
        request(
            "POST", "/v1/focus",
            JSONObject()
                .put("keyboardVisible", keyboardVisible)
                .put("hasEditableFocus", hasEditableFocus),
        )

    fun startRecording(
        pkg: String,
        hasEditableFocus: Boolean,
        supportsSetText: Boolean,
        domain: String = "",
    ): JSONObject? =
        request(
            "POST", "/v1/recording/start",
            JSONObject()
                .put("package", pkg)
                .put("domain", domain)
                .put("hasEditableFocus", hasEditableFocus)
                .put("supportsSetText", supportsSetText),
        )

    /** Turns the sound back on for the rest of the dictations that kept this device silent at [uptimeMs]. */
    fun unmute(uptimeMs: Long): Boolean = request("POST", "/v1/unmute", JSONObject().put("uptimeMs", uptimeMs))?.optBoolean("ok") == true

    fun reportServiceFailure(): JSONObject? = request("POST", "/v1/recording/service-failed")

    fun stopRecording(): JSONObject? = request("POST", "/v1/recording/stop")

    fun cancelRecording(): JSONObject? = request("POST", "/v1/recording/cancel")

    fun checkAppDictation(digest: String, label: String, pkg: String): JSONObject? =
        request(
            "POST", "/v1/app-dictation/check",
            JSONObject().put("app", digest).put("name", label).put("package", pkg),
        )

    fun approveAppDictation(digest: String, name: String): JSONObject? =
        request("POST", "/v1/app-dictation/approve", JSONObject().put("app", digest).put("name", name))

    fun startAppDictation(digest: String, pkg: String): JSONObject? =
        request(
            "POST", "/v1/app-dictation/start",
            JSONObject().put("app", digest).put("package", pkg),
            timeoutMs = 9_000,
        )

    fun appDictationStatus(digest: String, session: String, since: Long, waitMs: Int): JSONObject? =
        request(
            "POST", "/v1/app-dictation/status",
            JSONObject().put("app", digest).put("session", session).put("since", since).put("waitMs", waitMs),
        )

    fun stopAppDictation(digest: String, session: String): JSONObject? =
        request("POST", "/v1/app-dictation/stop", JSONObject().put("app", digest).put("session", session))

    /** Cancels whatever this app has running, so it also covers a start that was not answered. */
    fun cancelAppDictation(digest: String): JSONObject? =
        request("POST", "/v1/app-dictation/cancel", JSONObject().put("app", digest))

    fun retryTranscription(): JSONObject? = request("POST", "/v1/recording/retry")

    fun ackInsertion(
        seq: Long,
        success: Boolean,
        strategy: String,
        error: String?,
        pkg: String,
        discard: Boolean = false,
        copied: Boolean = false,
    ): JSONObject? =
        request(
            "POST", "/v1/insertion/ack",
            JSONObject()
                .put("seq", seq)
                .put("success", success)
                .put("strategy", strategy)
                .put("error", error ?: "")
                .put("package", pkg)
                .put("discard", discard)
                .put("copied", copied),
        )

    /** Text around the caret. It is only used to format the pending insertion and is never stored. */
    class CaretText(
        val left: String,
        val right: String,
        val selected: String,
        val leftReliable: Boolean,
        val rightReliable: Boolean,
        val field: FieldNames,
    )

    /** What the app calls the field. Only used to recognise a search box. */
    class FieldNames(
        val viewId: String,
        val webRole: String,
        val hint: String,
        val description: String,
        val multiline: Boolean,
    )

    fun formatInsertion(seq: Long, caret: CaretText, timeoutMs: Int = 500): String? =
        request(
            "POST", "/v1/insertion/format",
            JSONObject()
                .put("seq", seq)
                .put("left", caret.left)
                .put("right", caret.right)
                .put("selected", caret.selected)
                .put("leftReliable", caret.leftReliable)
                .put("rightReliable", caret.rightReliable)
                .put("viewId", caret.field.viewId)
                .put("webRole", caret.field.webRole)
                .put("hint", caret.field.hint)
                .put("description", caret.field.description)
                .put("multiline", caret.field.multiline),
            timeoutMs = timeoutMs.coerceIn(1, 500),
        )?.optString("text", "")?.takeIf { it.isNotEmpty() }

    fun pushCredential(provider: String, key: String): JSONObject? =
        request(
            "POST", "/v1/credential",
            JSONObject().put("provider", provider).put("key", key),
        )

    fun clearCredentials(): JSONObject? = request("POST", "/v1/credentials/clear")

    fun takeKeystorePending(): Pair<String, String>? {
        val json = request("GET", "/v1/keystore/pending") ?: return null
        if (json.isNull("provider")) return null
        return Pair(json.optString("provider", ""), json.optString("key", ""))
    }
}
