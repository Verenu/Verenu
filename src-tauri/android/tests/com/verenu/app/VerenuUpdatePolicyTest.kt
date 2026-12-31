package com.verenu.app

import com.verenu.app.VerenuUpdatePolicy.Signers
import com.verenu.app.VerenuUpdatePolicy.Verdict
import org.junit.Assert.assertEquals
import org.junit.Test

class VerenuUpdatePolicyTest {
  private val release = Signers(setOf("release-key"))
  private val debug = Signers(setOf("debug-key"))
  private val handover = Signers(setOf("release-key"), past = setOf("debug-key"))

  @Test fun acceptsUpgradeAndSameVersionReinstallWithTheSameKey() {
    assertEquals(Verdict.INSTALL, check(version = 101))
    assertEquals(Verdict.INSTALL, check(version = 100))
  }

  @Test fun acceptsTheNewKeyOverAHandoverBuild() {
    assertEquals(Verdict.INSTALL, check(installed = handover, candidate = release))
    assertEquals(Verdict.INSTALL, check(installed = handover, candidate = handover))
    assertEquals(Verdict.INSTALL, check(installed = release, candidate = handover))
  }

  @Test fun acceptsAHandoverFromTheInstalledKey() {
    assertEquals(Verdict.INSTALL, check(installed = debug, candidate = handover))
  }

  @Test fun reportsAnUnrelatedKeyAsDifferent() {
    val other = Signers(setOf("other-key"))
    assertEquals(Verdict.DIFFERENT_KEY, check(candidate = other))
    assertEquals(Verdict.DIFFERENT_KEY, check(installed = handover, candidate = other))
    assertEquals(Verdict.DIFFERENT_KEY, check(installed = debug, candidate = release))
    assertEquals(Verdict.DIFFERENT_KEY, check(candidate = Signers(setOf("release-key", "extra-key"))))
    // A shared old key is not enough: this handover went to another key.
    assertEquals(Verdict.DIFFERENT_KEY,
      check(installed = handover, candidate = Signers(setOf("other-key"), past = setOf("debug-key"))))
  }

  @Test fun blocksOtherProblemsWithoutCallingTheKeyDifferent() {
    assertEquals(Verdict.INCOMPATIBLE, check(version = 99))
    assertEquals(Verdict.INCOMPATIBLE, check(version = 99, installed = handover))
    assertEquals(Verdict.INCOMPATIBLE, check(name = "com.example.other"))
    assertEquals(Verdict.INCOMPATIBLE, check(candidate = Signers(emptySet())))
    assertEquals(Verdict.INCOMPATIBLE, check(installed = Signers(emptySet())))
    assertEquals(Verdict.INCOMPATIBLE, check(installed = handover, candidate = debug))
  }

  private fun check(
    version: Long = 101,
    name: String = "com.verenu.app",
    installed: Signers = release,
    candidate: Signers = release,
  ) = VerenuUpdatePolicy.check("com.verenu.app", name, 100, version, installed, candidate)
}
