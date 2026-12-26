package com.verenu.app

import android.app.Activity
import android.content.pm.PackageManager
import android.graphics.drawable.Drawable
import android.os.Build
import java.security.MessageDigest

/** The app that will receive the result, as Android reports it. */
internal class VerenuCaller(
    val packageName: String,
    val name: String,
    val icon: Drawable,
    val digest: String,
) {
    companion object {
        fun of(activity: Activity): VerenuCaller? {
            // Null when there is nobody to return a result to.
            val packageName = activity.callingPackage ?: return null
            if (Build.VERSION.SDK_INT >= 34) {
                // Android reports the launcher only if it shares its identity. A different app
                // here means one app forwarded another app's request.
                val launcher = activity.launchedFromPackage
                if (launcher != null && launcher != packageName) return null
            }
            val packages = activity.packageManager
            return try {
                val digest = digest(packageName, signers(packages, packageName)) ?: return null
                val app = packages.getApplicationInfo(packageName, 0)
                VerenuCaller(
                    packageName,
                    VerenuDictateContract.displayName(packages.getApplicationLabel(app).toString(), packageName),
                    packages.getApplicationIcon(app),
                    digest,
                )
            } catch (_: PackageManager.NameNotFoundException) {
                null
            }
        }

        private fun signers(packages: PackageManager, packageName: String): List<ByteArray> {
            val signatures = if (Build.VERSION.SDK_INT >= 28) {
                packages.getPackageInfo(packageName, PackageManager.GET_SIGNING_CERTIFICATES)
                    .signingInfo?.apkContentsSigners
            } else {
                @Suppress("DEPRECATION")
                packages.getPackageInfo(packageName, PackageManager.GET_SIGNATURES).signatures
            }
            return signatures.orEmpty().map { it.toByteArray() }
        }

        /** Identifies a grant. Another package or another signing certificate gives another value. */
        fun digest(packageName: String, certificates: List<ByteArray>): String? {
            if (packageName.isEmpty() || certificates.isEmpty()) return null
            val hash = MessageDigest.getInstance("SHA-256")
            hash.update("verenu-android-app:$packageName\u0000".toByteArray(Charsets.UTF_8))
            certificates.map { hex(MessageDigest.getInstance("SHA-256").digest(it)) }.distinct().sorted()
                .forEach { hash.update(it.toByteArray(Charsets.US_ASCII)) }
            return hex(hash.digest())
        }

        private fun hex(bytes: ByteArray): String = bytes.joinToString("") { "%02x".format(it.toInt() and 0xff) }
    }
}
