package com.verenu.app

import org.junit.Assert.assertEquals
import org.junit.Test

class VerenuBrowserDomainTest {
    @Test fun onlyAddressesGiveAHost() {
        for ((raw, host) in listOf(
            "https://www.example.com/path?q=1#top" to "example.com",
            "https://mail.google.com/mail/u/0/" to "mail.google.com",
            "github.com" to "github.com",
            "  Example.com " to "example.com",
            "http://user:pw@localhost.test:8080/x" to "localhost.test",
            "best pizza near me" to "",
            "Search or type URL" to "",
            "" to "",
            "localhost" to "",
        )) assertEquals(raw, host, VerenuAccessibilityService.hostFromAddressText(raw))
    }
}
