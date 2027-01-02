package com.mobilerclone

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.NetworkCapabilities.TRANSPORT_CELLULAR
import android.net.NetworkCapabilities.TRANSPORT_VPN
import android.net.NetworkCapabilities.TRANSPORT_WIFI
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.shadows.ShadowNetworkCapabilities

@RunWith(RobolectricTestRunner::class)
class BackgroundJobsTest {
    private fun network(vararg transports: Int): NetworkCapabilities = ShadowNetworkCapabilities.newInstance().also { found ->
        transports.forEach { shadowOf(found).addTransportType(it) }
    }

    @Test
    fun `jobs wait when suspended and on mobile data`() {
        val saved = mutableListOf<JobSettings>()
        val jobs = BackgroundJobs { saved += it }
        assertNull(jobs.hold.value)
        jobs.setMobileData(true)
        assertEquals(JobHold.MOBILE_DATA, jobs.hold.value)
        jobs.change { it.copy(suspended = true) }
        assertEquals(JobHold.SUSPENDED, jobs.hold.value)
        jobs.setMobileData(false)
        assertEquals(JobHold.SUSPENDED, jobs.hold.value)
        jobs.change { it.copy(suspended = false) }
        assertNull(jobs.hold.value)
        jobs.change { it.copy(waitForWifi = false) }
        jobs.change { it }
        jobs.setMobileData(true)
        assertNull(jobs.hold.value)
        assertEquals(
            listOf(JobSettings(suspended = true), JobSettings(), JobSettings(waitForWifi = false)), saved
        )
        assertEquals(JobHold.SUSPENDED, BackgroundJobs(JobSettings(suspended = true)).hold.value)
    }

    @Test
    fun `the connection of the phone is followed`() {
        assertEquals(true, network(TRANSPORT_CELLULAR).isMobileData())
        assertEquals(true, network(TRANSPORT_CELLULAR, TRANSPORT_VPN).isMobileData())
        assertEquals(false, network(TRANSPORT_WIFI).isMobileData())
        assertEquals(false, network(TRANSPORT_WIFI, TRANSPORT_CELLULAR, TRANSPORT_VPN).isMobileData())
        assertEquals(false, (null as NetworkCapabilities?).isMobileData())

        val context: Context = RuntimeEnvironment.getApplication()
        val connectivity = context.getSystemService(ConnectivityManager::class.java)
        val active = connectivity.activeNetwork!!
        shadowOf(connectivity).setNetworkCapabilities(active, network(TRANSPORT_CELLULAR))
        val jobs = BackgroundJobs()
        jobs.watchConnection(context)
        assertEquals(JobHold.MOBILE_DATA, jobs.hold.value)
        val callback = shadowOf(connectivity).networkCallbacks.single()
        callback.onLost(active)
        assertEquals("nothing starts while there is no connection", JobHold.MOBILE_DATA, jobs.hold.value)
        callback.onCapabilitiesChanged(active, network(TRANSPORT_WIFI))
        assertNull(jobs.hold.value)
        callback.onCapabilitiesChanged(active, network(TRANSPORT_CELLULAR))
        assertEquals(JobHold.MOBILE_DATA, jobs.hold.value)
    }
}
