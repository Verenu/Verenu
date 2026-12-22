package com.verenu.app

import org.junit.Assert.assertEquals
import org.junit.Test

class VerenuApplicationTest {
    @Test fun onlyOldAnalyticsPreferencesAreRemoved() {
        assertEquals(
            listOf("verenu_analytics_identity", "posthog-android-token"),
            VerenuApplication.oldAnalyticsPreferences(
                listOf("verenu_permission_requests", "verenu_analytics_identity", "posthog-android-token", "verenu_keys"),
            ),
        )
    }
}
