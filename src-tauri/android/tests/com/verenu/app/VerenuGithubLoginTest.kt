package com.verenu.app

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VerenuGithubLoginTest {
    @Test fun theGithubLoginIsNoProviderAndHasItsOwnNames() {
        assertFalse(VerenuKeystore.KNOWN_PROVIDERS.any { it.contains("github") })
        assertTrue(VerenuKeystore.isGithubLoginName("github_login"))
        assertTrue(VerenuKeystore.isGithubLoginName("github_login_check"))
        for (name in VerenuKeystore.KNOWN_PROVIDERS.map(VerenuKeystore::keyFor) + listOf("", "legal_install_secret", "github_login_x")) {
            assertFalse(name, VerenuKeystore.isGithubLoginName(name))
        }
    }
}
