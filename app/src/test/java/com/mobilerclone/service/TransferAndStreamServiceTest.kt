package com.mobilerclone.service

import android.app.ForegroundServiceStartNotAllowedException
import android.app.Notification
import android.app.Service
import android.content.Context
import android.content.Intent
import androidx.test.core.app.ApplicationProvider
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.shadows.ShadowService

@RunWith(RobolectricTestRunner::class)
class TransferAndStreamServiceTest {
    private fun start(id: Int): TransferAndStreamService {
        val context = ApplicationProvider.getApplicationContext<Context>()
        val intent = Intent(context, TransferAndStreamService::class.java)
            .setAction(TransferAndStreamService.ACTION_SYNC_TRANSFERS)
        return Robolectric.buildService(TransferAndStreamService::class.java, intent).create().startCommand(0, id).get()
    }

    private fun waitUntilStopped(service: Service) {
        repeat(200) {
            if (Shadows.shadowOf(service).isStoppedBySelf) return
            Thread.sleep(20)
        }
        throw AssertionError("The service goes on without anything to do")
    }

    /** With another start on its way, stopping ends the app: "did not then call Service.startForeground()". */
    @Test
    fun `it only stops for the starts that have arrived`() {
        val service = start(7)
        waitUntilStopped(service)
        assertEquals(7, Shadows.shadowOf(service).stopSelfResultId)
    }

    @Test
    @Config(shadows = [Refused::class])
    fun `the app goes on when Android refuses the foreground`() {
        val service = start(1)
        waitUntilStopped(service)
        assertTrue(Shadows.shadowOf(service).isStoppedBySelf)
    }

    @Implements(Service::class)
    class Refused : ShadowService() {
        @Implementation
        override fun startForeground(id: Int, notification: Notification?, types: Int): Unit =
            throw ForegroundServiceStartNotAllowedException("Time limit already exhausted for foreground service type dataSync")
    }
}
