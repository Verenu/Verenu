package com.verenu.app

internal object VerenuUpdatePolicy {
  const val DOWNLOAD_DIRECTORY = "verenu-updates"

  enum class Verdict { INSTALL, DIFFERENT_KEY, INCOMPATIBLE }

  /** [past] holds the keys that handed over to [current], as proven by the APK itself. */
  data class Signers(val current: Set<String>, val past: Set<String> = emptySet())

  fun check(
    installedPackage: String,
    candidatePackage: String,
    installedVersion: Long,
    candidateVersion: Long,
    installed: Signers,
    candidate: Signers,
  ): Verdict = when {
    candidatePackage != installedPackage -> Verdict.INCOMPATIBLE
    // Unreadable signers prove nothing, so they never lead to advice to uninstall.
    installed.current.isEmpty() || candidate.current.isEmpty() -> Verdict.INCOMPATIBLE
    candidate.current == installed.current || candidate.takesOverFrom(installed) ->
      if (candidateVersion >= installedVersion) Verdict.INSTALL else Verdict.INCOMPATIBLE
    // An APK from before the handover. Android refuses it, but a newer one still installs.
    installed.takesOverFrom(candidate) -> Verdict.INCOMPATIBLE
    else -> Verdict.DIFFERENT_KEY
  }

  // Android only supports handovers between single keys.
  private fun Signers.takesOverFrom(older: Signers) =
    current.size == 1 && older.current.size == 1 && older.current.single() in past
}
